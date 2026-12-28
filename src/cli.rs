use clap::{Parser, Subcommand};
use clap_complete::Shell;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Update configured AUR packages
    Update(UpdateArgs),

    /// Generate shell completion script to stdout
    Completions {
        /// Shell to generate completions for
        shell: Shell,
    },
}

#[derive(Debug, Parser)]
pub struct UpdateArgs {
    /// Path to packages.toml
    #[arg(short, long, value_name = "PATH")]
    pub config: PathBuf,

    /// Update only one package
    #[arg(short, long, value_name = "NAME")]
    pub package: Option<String>,

    /// Check versions and tools without changing package files
    #[arg(long)]
    pub dry_run: bool,

    /// Continue after package errors, but exit nonzero if any package failed
    #[arg(long)]
    pub keep_going: bool,

    /// Write changed packages, one per line, to this file
    ///
    /// Each line is tab-separated as: package name, new version.
    /// In dry-run mode, writes packages that would change.
    /// With --keep-going, writes successful changes even if other packages fail.
    #[arg(long, value_name = "PATH")]
    pub changed_packages_out: Option<PathBuf>,
}
