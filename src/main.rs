#[macro_use]
mod lang;
mod cli;
mod engine;
mod error;
mod parser;

use clap::Parser as ClapParser;
use error::CliResult;
use std::path::PathBuf;

/// redb-cli — A SQL-like interactive shell for the redb embedded database.
#[derive(ClapParser)]
#[command(name = "redb-cli")]
#[command(version, group = clap::ArgGroup::new("report").args(["inspect", "dump"]).multiple(true))]
#[command(about = "A SQL-like CLI for the redb embedded key-value database")]
struct Cli {
    /// Interface language (switch with .lang in the shell)
    #[arg(long, value_enum, default_value = "zh")]
    lang: lang::Language,

    /// Read-only analysis of every user table, then exit
    #[arg(long, requires = "file")]
    inspect: bool,

    /// Include all key/value pairs in the read-only analysis
    #[arg(long, requires = "file")]
    dump: bool,

    /// Output the exact on-disk bytes of each dumped key and value as hex
    #[arg(long, requires = "dump")]
    raw: bool,

    /// Emit newline-delimited JSON with string keys and values
    #[arg(long, requires = "report")]
    jsonl: bool,

    /// Select an exact table name (repeatable)
    #[arg(long, requires = "report")]
    table: Vec<String>,

    /// Publish the report to a new file only after successful completion
    #[arg(short, long, requires = "report")]
    output: Option<PathBuf>,

    /// Check integrity on a temporary copy
    #[arg(long, requires = "file", conflicts_with_all = ["report", "backup"])]
    check: bool,

    /// Copy an existing database to a new file without overwriting
    #[arg(long, requires = "file", conflicts_with = "report")]
    backup: Option<PathBuf>,

    /// Path to a redb database file to open
    #[arg(value_name = "FILE")]
    file: Option<String>,
}

fn main() {
    let cli = Cli::parse();
    cli.lang.activate();
    if let Err(error) = run(cli) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> CliResult<()> {
    if cli.inspect || cli.dump || cli.check || cli.backup.is_some() {
        let path = std::path::Path::new(cli.file.as_deref().expect("required by clap"));
        if cli.check {
            return engine::maintenance::check(path);
        }
        if let Some(dest) = &cli.backup {
            return engine::maintenance::backup(path, dest);
        }
        let report = |writer: &mut dyn std::io::Write| {
            let mut out = std::io::BufWriter::with_capacity(65536, writer);
            engine::meta::inspect(path, &cli.table, cli.dump, cli.raw, cli.jsonl, &mut out)
        };
        return match &cli.output {
            Some(dest) => engine::maintenance::write_new(dest, |file| report(file.as_file_mut())),
            None => report(&mut std::io::stdout().lock()),
        };
    }
    let mut repl = cli::Repl::new();

    // If a file path was provided, open it on startup
    if let Some(ref path) = cli.file {
        if !repl.open_on_start(path) {
            std::process::exit(1);
        }
    }

    // Run the interactive REPL
    repl.run();
    Ok(())
}
