use clap::Parser;

#[derive(Parser)]
#[command(
    name = "veyveytool-unpack",
    version,
    about = "Inspect and extract FromSoftware BDT archives"
)]
struct Cli {
    /// Print the licences of the software and data in this program.
    #[arg(long, exclusive = true)]
    licenses: bool,
    #[command(subcommand)]
    action: Option<veyveytool_unpacker::cli::Action>,
}

fn main() -> anyhow::Result<()> {
    let args = Cli::parse();
    if args.licenses {
        return Ok(veyveytool_notices::print()?);
    }
    let Some(action) = args.action else {
        use clap::CommandFactory;
        Cli::command().print_help()?;
        return Ok(());
    };
    veyveytool_unpacker::cli::run(veyveytool_unpacker::cli::Command { action })
}
