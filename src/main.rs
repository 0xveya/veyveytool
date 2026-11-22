mod app;
mod practice;
mod saves;

fn main() -> anyhow::Result<()> {
    app::run(app::Tab::Home)?;
    Ok(())
}
