use std::{
    cmp::Ordering,
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    thread,
};

use thiserror::Error;
use tracing::{info, warn};

use crate::{
    arch,
    config::{Config, PackageConfig},
    pkgbuild::{Pkgbuild, validate_pkgver},
    sources::SourceClient,
};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Config(#[from] crate::config::Error),

    #[error(transparent)]
    Sources(#[from] crate::sources::Error),

    #[error(transparent)]
    Pkgbuild(#[from] crate::pkgbuild::Error),

    #[error(transparent)]
    Arch(#[from] crate::arch::Error),

    #[error("no enabled package named '{package}' found in config")]
    PackageNotFound { package: String },

    #[error("no enabled packages found in config")]
    NoEnabledPackages,

    #[error("package directory does not exist: {path}")]
    MissingPackageDir { path: PathBuf },

    #[error("PKGBUILD does not exist: {path}")]
    MissingPkgbuildFile { path: PathBuf },

    #[error("failed to back up package files in {dir}")]
    Backup {
        dir: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("rollback failed: {error}; remaining backups kept in {backup}")]
    Rollback {
        backup: PathBuf,
        error: io::Error,
        #[source]
        source: Box<Error>,
    },

    #[error("failed to write changed packages to {path}")]
    WriteChangedPackages {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("failed package updates: {count}")]
    PackageFailures { count: usize },

    #[error("[{package}] update failed")]
    PackageUpdate {
        package: String,
        #[source]
        source: Box<Error>,
    },
}

impl Error {
    fn package_update(package: impl Into<String>, source: Error) -> Self {
        Self::PackageUpdate {
            package: package.into(),
            source: Box::new(source),
        }
    }
}

#[derive(Debug)]
pub struct RunOptions {
    pub config_path: PathBuf,
    pub package_filter: Option<String>,
    pub dry_run: bool,
    pub changed_packages_out: Option<PathBuf>,
}

#[derive(Debug)]
struct PackageOutcome {
    name: String,
    old_version: String,
    new_version: String,
    changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSummary {
    pub changed_packages: Vec<ChangedPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedPackage {
    pub name: String,
    pub old_version: String,
    pub new_version: String,
}

pub fn run(options: RunOptions) -> Result<UpdateSummary> {
    run_with_error_handler(options, Err)
}

pub(crate) fn run_with_error_handler(
    options: RunOptions,
    on_package_error: impl FnMut(Error) -> Result<()>,
) -> Result<UpdateSummary> {
    let config = Config::from_path(&options.config_path)?;

    if options.dry_run {
        arch::verify_tools()?;
    }

    let packages = selected_packages(&config, options.package_filter.as_deref())?;
    let source_client = SourceClient::new()?;
    let (outcomes, failed) = update_packages(
        packages,
        options.dry_run,
        |package| check_version(package, &source_client),
        on_package_error,
    )?;

    let summary = UpdateSummary::from_outcomes(&outcomes);
    if failed == 0 || !summary.changed_packages.is_empty() {
        print_summary(&outcomes, options.dry_run);
    }

    if let Some(path) = &options.changed_packages_out {
        summary.write_changed_packages(path)?;
    }

    if failed > 0 {
        return Err(Error::PackageFailures { count: failed });
    }
    Ok(summary)
}

fn selected_packages<'a>(
    config: &'a Config,
    package_filter: Option<&str>,
) -> Result<Vec<&'a PackageConfig>> {
    let packages: Vec<_> = config
        .packages
        .iter()
        .filter(|package| package.enabled)
        .filter(|package| {
            package_filter
                .map(|wanted| package.name == wanted)
                .unwrap_or(true)
        })
        .collect();

    if packages.is_empty() {
        if let Some(wanted) = package_filter {
            return Err(Error::PackageNotFound {
                package: wanted.to_owned(),
            });
        }
        return Err(Error::NoEnabledPackages);
    }

    Ok(packages)
}

fn update_packages(
    packages: Vec<&PackageConfig>,
    dry_run: bool,
    check: impl Fn(&PackageConfig) -> Result<String> + Sync,
    mut on_package_error: impl FnMut(Error) -> Result<()>,
) -> Result<(Vec<PackageOutcome>, usize)> {
    const MAX_CHECKS: usize = 4;
    thread::scope(|scope| {
        let mut checks = packages.into_iter().map(|package| {
            let job = scope.spawn(|| check(package));
            (package, job)
        });
        // Start a bounded window of lookups, then consume it in config order.
        let mut pending: VecDeque<_> = checks.by_ref().take(MAX_CHECKS).collect();
        let mut outcomes = Vec::new();
        let mut failed = 0;
        while let Some((package, job)) = pending.pop_front() {
            let version = job.join().expect("upstream version check panicked");
            match version.and_then(|version| update_package(package, version, dry_run)) {
                Ok(outcome) => outcomes.push(outcome),
                Err(source) => {
                    on_package_error(Error::package_update(&package.name, source))?;
                    failed += 1;
                }
            }
            if let Some(next) = checks.next() {
                pending.push_back(next);
            }
        }
        Ok((outcomes, failed))
    })
}

fn check_version(package: &PackageConfig, source_client: &SourceClient) -> Result<String> {
    let package_dir = Path::new(&package.path);
    if !package_dir.is_dir() {
        return Err(Error::MissingPackageDir {
            path: package_dir.to_owned(),
        });
    }

    let pkgbuild_path = package_dir.join("PKGBUILD");
    if !pkgbuild_path.is_file() {
        return Err(Error::MissingPkgbuildFile {
            path: pkgbuild_path,
        });
    }

    let new_version = source_client.latest_version(package)?;
    validate_pkgver(&new_version)?;
    Ok(new_version)
}

fn update_package(
    package: &PackageConfig,
    new_version: String,
    dry_run: bool,
) -> Result<PackageOutcome> {
    let package_dir = Path::new(&package.path);
    let pkgbuild_path = package_dir.join("PKGBUILD");
    let pkgbuild = Pkgbuild::read(&pkgbuild_path)?;
    let old_version = pkgbuild.pkgver().to_owned();
    let ordering = if new_version == old_version {
        Ordering::Equal
    } else {
        arch::compare_versions(&new_version, &old_version)?
    };

    if ordering != Ordering::Greater {
        if ordering == Ordering::Less {
            warn!(
                "[{}] skipping downgrade from {old_version} to {new_version}",
                package.name
            );
        } else {
            info!("[{}] already up to date ({old_version})", package.name);
        }
        return Ok(PackageOutcome {
            name: package.name.clone(),
            old_version,
            new_version,
            changed: false,
        });
    }

    let updated = pkgbuild.with_version(&new_version, package.reset_pkgrel)?;
    if dry_run {
        info!(
            "[{}] would update PKGBUILD from {} to {}",
            package.name, old_version, new_version
        );
        if package.reset_pkgrel {
            info!("[{}] would reset pkgrel to 1", package.name);
        }
    } else {
        info!(
            "[{}] updating PKGBUILD from {} to {}",
            package.name, old_version, new_version
        );
        with_rollback(package_dir, || {
            Pkgbuild::write(&pkgbuild_path, &updated)?;
            arch::regenerate(package_dir)?;
            Ok(())
        })?;
    }

    Ok(PackageOutcome {
        name: package.name.clone(),
        old_version,
        new_version,
        changed: true,
    })
}

fn backup_files(dir: &Path) -> io::Result<(tempfile::TempDir, bool)> {
    // Keep copies on the same filesystem so restoration only needs a rename.
    let backup = tempfile::tempdir_in(dir)?;
    for name in ["PKGBUILD", ".SRCINFO"] {
        let path = dir.join(name);
        let metadata = match path.symlink_metadata() {
            Err(e) if name == ".SRCINFO" && e.kind() == io::ErrorKind::NotFound => {
                return Ok((backup, false));
            }
            result => result?,
        };
        if !metadata.is_file() {
            return Err(io::Error::other(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        fs::copy(path, backup.path().join(name))?;
    }
    Ok((backup, true))
}

fn with_rollback(dir: &Path, update: impl FnOnce() -> Result<()>) -> Result<()> {
    let (backup, had_srcinfo) = backup_files(dir).map_err(|source| Error::Backup {
        dir: dir.to_owned(),
        source,
    })?;
    let Err(source) = update() else {
        return Ok(());
    };

    // Attempt both restorations even if one fails.
    let pkgbuild = fs::rename(backup.path().join("PKGBUILD"), dir.join("PKGBUILD"));
    let srcinfo = dir.join(".SRCINFO");
    let metadata = if had_srcinfo {
        fs::rename(backup.path().join(".SRCINFO"), srcinfo)
    } else {
        match fs::remove_file(srcinfo) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    };
    if let Err(error) = pkgbuild.and(metadata) {
        return Err(Error::Rollback {
            backup: backup.keep(),
            error,
            source: Box::new(source),
        });
    }
    Err(source)
}

fn print_summary(outcomes: &[PackageOutcome], dry_run: bool) {
    let changed: Vec<_> = outcomes.iter().filter(|outcome| outcome.changed).collect();

    if changed.is_empty() {
        info!("No updates were necessary.");
        return;
    }

    if dry_run {
        warn!("Dry run: no package files were changed.");
        info!("Planned package updates:");
    } else {
        info!("Updated packages:");
    }

    for outcome in changed {
        info!(
            "  - {}: {} -> {}",
            outcome.name, outcome.old_version, outcome.new_version
        );
    }
}

impl UpdateSummary {
    fn from_outcomes(outcomes: &[PackageOutcome]) -> Self {
        let changed_packages = outcomes
            .iter()
            .filter(|outcome| outcome.changed)
            .map(|outcome| ChangedPackage {
                name: outcome.name.clone(),
                old_version: outcome.old_version.clone(),
                new_version: outcome.new_version.clone(),
            })
            .collect();

        Self { changed_packages }
    }

    fn write_changed_packages(&self, path: &Path) -> Result<()> {
        let mut contents = self
            .changed_packages
            .iter()
            .map(|package| format!("{}\t{}", package.name, package.new_version))
            .collect::<Vec<_>>()
            .join("\n");
        if !contents.is_empty() {
            contents.push('\n');
        }

        fs::write(path, contents).map_err(|source| Error::WriteChangedPackages {
            path: path.to_owned(),
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        sync::{Mutex, mpsc},
        time::Duration,
    };

    use super::*;

    #[test]
    fn overlaps_four_checks_but_stops_scheduling_on_first_error() {
        let first: PackageConfig = toml::from_str(
            r#"
            name = "first"
            path = "first"
            source = "npm"
            npm_package = "demo"
            "#,
        )
        .unwrap();
        let later = PackageConfig {
            name: "later".into(),
            ..first.clone()
        };
        let packages = vec![&first, &later, &later, &later, &later, &later];
        let (started, events) = mpsc::channel();
        let events = Mutex::new(events);

        let result = update_packages(
            packages,
            true,
            |package| {
                if package.name == "first" {
                    // The first check cannot finish until the other three have started.
                    for _ in 0..3 {
                        events
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(5))
                            .unwrap();
                    }
                } else {
                    started.send(()).unwrap();
                }
                Err(Error::MissingPackageDir {
                    path: package.path.clone().into(),
                })
            },
            Err,
        );

        assert!(matches!(result, Err(Error::PackageUpdate { package, .. }) if package == "first"));
        assert!(events.into_inner().unwrap().try_recv().is_err());
    }

    #[test]
    fn writes_changed_packages_with_new_versions() {
        let path = env::temp_dir().join(format!(
            "aur-updater-changed-packages-{}",
            std::process::id()
        ));
        let summary = UpdateSummary {
            changed_packages: vec![
                ChangedPackage {
                    name: "first".to_owned(),
                    old_version: "1.0.0".to_owned(),
                    new_version: "1.1.0".to_owned(),
                },
                ChangedPackage {
                    name: "second".to_owned(),
                    old_version: "2.0.0".to_owned(),
                    new_version: "2.1.0".to_owned(),
                },
            ],
        };

        summary.write_changed_packages(&path).unwrap();

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "first\t1.1.0\nsecond\t2.1.0\n"
        );
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn writes_empty_changed_package_file_when_nothing_changed() {
        let path = env::temp_dir().join(format!(
            "aur-updater-no-changed-packages-{}",
            std::process::id()
        ));
        let summary = UpdateSummary {
            changed_packages: Vec::new(),
        };

        summary.write_changed_packages(&path).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "");
        fs::remove_file(path).unwrap();
    }
}
