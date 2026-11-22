mod app;
mod practice;
mod runs;
mod saves;

fn main() -> anyhow::Result<()> {
    app::run(app::Tab::Home)?;
    Ok(())
}
