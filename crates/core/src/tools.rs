//! Launch the optional terminal frontend from a desktop integration.
pub fn open_terminal(binary: &std::path::Path) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        std::process::Command::new(binary)
            .arg("tui")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()?;
        Ok(())
    }
    #[cfg(unix)]
    {
        for (terminal, flag) in [
            ("xdg-terminal-exec", "--"),
            ("foot", "--"),
            ("konsole", "-e"),
            ("gnome-terminal", "--"),
            ("kitty", "--"),
            ("alacritty", "-e"),
            ("xterm", "-e"),
        ] {
            if terminal == "foot" && std::env::var_os("WAYLAND_DISPLAY").is_none() {
                continue;
            }
            match std::process::Command::new(terminal)
                .args([flag])
                .arg(binary)
                .arg("tui")
                .spawn()
            {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        anyhow::bail!("No terminal launcher found. Run 'veyveytool tui' in your terminal.")
    }
}
