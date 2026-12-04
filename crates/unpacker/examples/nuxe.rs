//! Standalone unpacker: `cargo run -p veyveytool-unpacker --features cli --example nuxe -- --help`.
use clap::Parser;

fn main() -> anyhow::Result<()> {
    veyveytool_unpacker::cli::run(veyveytool_unpacker::cli::Command::parse())
}
