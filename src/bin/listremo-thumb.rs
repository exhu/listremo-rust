use clap::Parser;
use listremo::thumb::cli::{run_thumb_app, ThumbCli};

fn main() {
    let cli = ThumbCli::parse();
    std::process::exit(run_thumb_app(cli));
}
