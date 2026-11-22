mod app;

fn main() -> anyhow::Result<()> {
    app::run(app::Tab::Home)?;
    Ok(())
}
