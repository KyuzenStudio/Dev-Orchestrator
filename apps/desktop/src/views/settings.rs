use super::*;
use crate::updates::Updates;
use orchestrator_app::projects::StartupPage;
use orchestrator_app::update::{REPOSITORY, VERSION};

impl Workspace {
    fn startup_section(&self, cx: &Context<Self>) -> Div {
        let choices = [
            (StartupPage::Welcome, "Welcome"),
            (StartupPage::LastProject, "Last project"),
        ];
        column()
            .flex_shrink_0()
            .gap_3()
            .child(self.section("STARTUP"))
            .child(
                row()
                    .gap_4()
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child("When Dev Orchestrator opens")
                            .child(caption("Services always start manually.")),
                    )
                    .child(row().children(choices.into_iter().map(|(page, label)| {
                        button(cx, label, SetStartupPage(page))
                            .when(self.startup_page == page, |button| {
                                button.primary().icon(IconName::Check)
                            })
                            .disabled(self.pending.is_some())
                    }))),
            )
    }

    fn update_section(&self, cx: &Context<Self>) -> Div {
        use Updates::*;
        let status = match &self.updates {
            Idle => format!("Check for stable releases from {REPOSITORY} on GitHub."),
            Checking => "Looking for a newer release on GitHub…".into(),
            Current => "You’re up to date.".into(),
            Available(release) if cfg!(debug_assertions) => format!(
                "{} is available. Development builds must be rebuilt manually.",
                release.tag()
            ),
            Available(release) => format!(
                "{} is available. Downloading won’t install it or stop services.",
                release.tag()
            ),
            Downloading { shown, .. } => format!("Downloading… {shown}%"),
            Ready(download) if self.active() => format!(
                "{} verified. Stop all services before installing.",
                download.tag()
            ),
            Ready(download) => format!(
                "{} verified. Install replaces the app and keeps a backup. Reopen to finish.",
                download.tag()
            ),
            Installing => "Backing up and replacing the application…".into(),
            Installed(tag) => {
                format!("{tag} installed. Close and reopen Dev Orchestrator to use it.")
            }
            Failed(message) => message.to_string(),
        };
        let action = match &self.updates {
            Idle | Current | Failed(_) => {
                Some(button(cx, "Check for updates", CheckUpdates).icon(IconName::RefreshCw))
            }
            Available(_) if !cfg!(debug_assertions) => {
                Some(button(cx, "Download update", DownloadUpdate).primary())
            }
            Ready(_) => Some(
                button(cx, "Install update", InstallUpdate)
                    .primary()
                    .disabled(self.locked()),
            ),
            _ => None,
        };
        column()
            .flex_shrink_0()
            .gap_3()
            .child(self.section("APP UPDATES"))
            .child(
                row()
                    .gap_4()
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child(format!("Dev Orchestrator  ·  {VERSION}"))
                            .child(
                                caption(status).when(matches!(self.updates, Failed(_)), |label| {
                                    label.text_color(rgb(ERROR))
                                }),
                            ),
                    )
                    .child(
                        Button::new("releases")
                            .small()
                            .tab_stop(true)
                            .ghost()
                            .icon(IconName::ExternalLink)
                            .label("Releases")
                            .tooltip(format!("Open {REPOSITORY} on GitHub"))
                            .on_click(|_, _, cx| {
                                cx.open_url(&format!("https://github.com/{REPOSITORY}/releases"))
                            }),
                    )
                    .when(matches!(self.updates, Ready(_)), |row| {
                        row.child(button(cx, "Discard", DiscardUpdate).ghost())
                    })
                    .children(action),
            )
    }

    pub(super) fn settings_view(&self, cx: &Context<Self>) -> Div {
        let shortcuts = if self.dashboard.is_some() {
            [
                ("Add project", "Ctrl+O"),
                ("Search logs", "Ctrl+F"),
                ("Validate and save configuration", "Ctrl+S"),
                ("Back", "Esc"),
            ]
        } else {
            [
                ("Open folder", "Ctrl+O"),
                ("New configuration", "Ctrl+N"),
                ("Open recent project", "Ctrl+1–9"),
                ("Back", "Esc"),
            ]
        };
        let density = if self.compact {
            "Show details"
        } else {
            "Compact rows"
        };
        let details = if self.compact {
            "Compact rows hide secondary service details in this window."
        } else {
            "Detailed rows show service descriptions, folders and dependencies in this window."
        };
        column()
            .flex_1()
            .p_5()
            .gap_6()
            .child(
                row()
                    .flex_shrink_0()
                    .justify_between()
                    .child(title("Workspace settings"))
                    .child(
                        button(cx, "Back", Show(Page::Home))
                            .icon(assets::IconName::ArrowLeft)
                            .tooltip("Esc")
                            .disabled(self.pending.is_some()),
                    ),
            )
            .child(
                column()
                    .id("settings-content")
                    .flex_1()
                    .overflow_y_scroll()
                    .gap_6()
                    .child(
                        column()
                            .flex_shrink_0()
                            .gap_3()
                            .child(self.section("APPEARANCE"))
                            .child(
                                row()
                                    .gap_4()
                                    .child(
                                        column()
                                            .flex_1()
                                            .gap_1()
                                            .child("Service density")
                                            .child(caption(details)),
                                    )
                                    .child(button(cx, density, Compact)),
                            ),
                    )
                    .child(self.startup_section(cx))
                    .child(self.update_section(cx))
                    .child(
                        column()
                            .flex_shrink_0()
                            .gap_2()
                            .child(self.section("KEYBOARD SHORTCUTS"))
                            .children(shortcuts.into_iter().map(|(action, keys)| {
                                row()
                                    .justify_between()
                                    .h(px(26.))
                                    .child(action)
                                    .child(caption(keys).font_family(self.mono_font))
                            })),
                    )
                    .child(
                        column()
                            .flex_shrink_0()
                            .gap_2()
                            .child(self.section("WORKSPACE"))
                            .children(
                                [
                                    ("Log history", "In memory · 1,000 lines or 512 KiB"),
                                    ("Service startup", "Manual"),
                                    ("Readiness checks", "Not enabled"),
                                ]
                                .into_iter()
                                .map(|(label, value)| {
                                    row()
                                        .justify_between()
                                        .h(px(26.))
                                        .child(label)
                                        .child(caption(value))
                                }),
                            ),
                    ),
            )
    }
}
