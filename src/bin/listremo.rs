use clap::Parser;
use listremo::cli::{run_app, Cli};

fn main() {
    let cli = Cli::parse();
    std::process::exit(run_app(cli));
}
