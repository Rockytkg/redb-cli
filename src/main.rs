mod cli;
mod engine;
mod error;
mod parser;

use clap::Parser as ClapParser;

/// redb-cli — A SQL-like interactive shell for the redb embedded database.
#[derive(ClapParser)]
#[command(name = "redb-cli")]
#[command(version = "0.1.0")]
#[command(about = "A SQL-like CLI for the redb embedded key-value database")]
struct Cli {
    /// Read-only analysis of every user table, then exit
    #[arg(long, requires = "file")]
    inspect: bool,

    /// Include all key/value pairs in the read-only analysis
    #[arg(long, requires = "file")]
    dump: bool,

    /// Output the exact on-disk bytes of each dumped key and value as hex
    #[arg(long, requires = "dump")]
    raw: bool,

    /// Path to a redb database file to open
    #[arg(value_name = "FILE")]
    file: Option<String>,
}

fn main() {
    let cli = Cli::parse();
    if cli.inspect || cli.dump {
        let mut out = std::io::BufWriter::new(std::io::stdout().lock());
        let path = std::path::Path::new(cli.file.as_deref().expect("required by clap"));
        if let Err(error) = engine::meta::inspect(path, cli.dump, cli.raw, &mut out) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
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
}
