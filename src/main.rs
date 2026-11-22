mod app;
mod practice;

fn main() -> anyhow::Result<()> {
    app::run(app::Tab::Home)?;
    Ok(())
}
