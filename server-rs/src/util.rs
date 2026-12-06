//! Small platform helpers.

use tokio::process::Command;

/// Keeps a child process (yt-dlp, ffmpeg) from opening a console window when the server runs inside the Windows app.
pub fn hide_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
