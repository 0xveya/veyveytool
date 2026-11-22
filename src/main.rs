mod app;
mod config;
mod practice;
mod runs;
mod saves;
mod sidebar;

fn main() -> anyhow::Result<()> {
    app::run(app::Tab::Home)?;
    Ok(())
}
