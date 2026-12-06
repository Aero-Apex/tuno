//! What changed in each release, shown once after an update. Keep it in step with the release notes.

pub struct ChangeItem {
    pub title: &'static str,
    pub text: Option<&'static str>,
}
pub struct ChangeSection {
    pub heading: &'static str,
    pub items: &'static [ChangeItem],
}
pub struct ChangeEntry {
    pub title: &'static str,
    pub sections: &'static [ChangeSection],
}

pub fn entry(version: &str) -> Option<&'static ChangeEntry> {
    CHANGELOG.iter().find(|(v, _)| *v == version).map(|(_, e)| e)
}

const fn item(title: &'static str, text: &'static str) -> ChangeItem {
    ChangeItem { title, text: Some(text) }
}

pub static CHANGELOG: &[(&str, ChangeEntry)] = &[
    (
        "1.2.1",
        ChangeEntry {
            title: "A new desktop app",
            sections: &[ChangeSection {
                heading: "Changed",
                items: &[
                    item("Rebuilt from the ground up", "The Windows and Mac apps are now one small program written in Rust. Each download is under 1 MB, and Windows no longer needs .NET."),
                    item("Setup inside the window", "Choosing where your music lives and entering your server now happens right here, in the same dark style as Tuno. Switching between this PC and a server no longer restarts the app."),
                    item("Sharp on every screen", "On Windows, Tuno stays crisp when you move it between monitors with different scaling."),
                ],
            }],
        },
    ),
    (
        "1.2.0",
        ChangeEntry {
            title: "Autoplay",
            sections: &[
                ChangeSection {
                    heading: "New",
                    items: &[item("Autoplay", "When your playlist or queue ends, Tuno keeps playing more songs from your library, starting with the artists you were listening to. Turn it off in Settings → Playback.")],
                },
                ChangeSection {
                    heading: "Fixed",
                    items: &[item("Music no longer stops after a few songs fail", "Songs that can't be played (for example when YouTube asks to confirm you're not a bot) are skipped, and the queue keeps going.")],
                },
            ],
        },
    ),
    (
        "1.1.6",
        ChangeEntry {
            title: "Tuno on this PC, and Discord",
            sections: &[
                ChangeSection {
                    heading: "New",
                    items: &[
                        item("Run Tuno on this PC", "No server needed. Songs download to this PC and stay private. Pick it at first start, or from the Tuno menu."),
                        item("Listening on Discord", "Your Discord profile shows what you are listening to, with the song and its progress, like Spotify. Discord must be open on this PC. Turn it off in This PC."),
                        item("This PC settings", "Settings → This PC shows where your music lives, and the Discord switch."),
                        item("What is new", "After an update, Tuno shows what changed."),
                    ],
                },
                ChangeSection {
                    heading: "Changed",
                    items: &[
                        item("Your library stays on one PC", "The on-PC library opens only on the PC it was made on. A copied folder won't open elsewhere."),
                        item("No log out on this PC", "Signing in is automatic on this PC, so Log out isn't shown."),
                    ],
                },
            ],
        },
    ),
];
