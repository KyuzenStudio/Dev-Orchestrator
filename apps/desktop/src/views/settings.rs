use super::*;
use crate::app::SettingsSection;
use crate::updates::Updates;
use gpui_kit::component::switch::Switch;
use orchestrator_app::projects::{CloseMode, Preferences, StartupPage};
use orchestrator_app::update::{REPOSITORY, VERSION};

const CONTENT_WIDTH: f32 = 820.;

impl SettingsSection {
    const ALL: [Self; 4] = [
        Self::General,
        Self::Services,
        Self::Shortcuts,
        Self::Updates,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Services => "Services",
            Self::Shortcuts => "Keyboard shortcuts",
            Self::Updates => "App updates",
        }
    }

    fn icon(self) -> assets::IconName {
        match self {
            Self::General => assets::IconName::SlidersHorizontal,
            Self::Services => assets::IconName::Monitor,
            Self::Shortcuts => assets::IconName::Keyboard,
            Self::Updates => assets::IconName::RefreshCw,
        }
    }
}

struct Setting {
    label: &'static str,
    description: String,
    keywords: &'static str,
    control: AnyElement,
    error: bool,
}

impl Setting {
    fn new(label: &'static str, description: impl Into<String>, control: impl IntoElement) -> Self {
        Self {
            label,
            description: description.into(),
            keywords: "",
            control: control.into_any_element(),
            error: false,
        }
    }

    fn keywords(mut self, keywords: &'static str) -> Self {
        self.keywords = keywords;
        self
    }

    fn matches(&self, query: &str, section: SettingsSection, group: &str) -> bool {
        let text = format!(
            "{} {group} {} {} {}",
            section.label(),
            self.label,
            self.description,
            self.keywords
        )
        .to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    }

    fn render(self) -> Div {
        row()
            .gap_5()
            .py_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.label),
                    )
                    .when(!self.description.is_empty(), |column| {
                        column.child(
                            caption(self.description)
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .when(self.error, |label| label.text_color(rgb(ERROR))),
                        )
                    }),
            )
            .child(div().flex_shrink_0().child(self.control))
    }
}

impl Workspace {
    fn settings_navigation(&self, searching: bool, cx: &Context<Self>) -> Div {
        column()
            .w(px(210.))
            .flex_shrink_0()
            .bg(rgb(0x181c23))
            .border_r_1()
            .border_color(rgb(BORDER))
            .px_3()
            .py_4()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .text_size(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Workspace settings"),
            )
            .child(
                div().my_3().child(
                    Input::new(&self.settings_search)
                        .prefix(
                            Icon::new(IconName::Search)
                                .with_size(px(14.))
                                .text_color(rgb(MUTED)),
                        )
                        .cleanable(true),
                ),
            )
            .children(SettingsSection::ALL.into_iter().map(|section| {
                let selected = !searching && section == self.settings_section;
                let label = section.label();
                div()
                    .rounded_md()
                    .when(selected, |nav| nav.bg(rgb(0x2a323f)))
                    .child(
                        action_button(cx, label, SelectSettings(section))
                            .ghost()
                            .w_full()
                            .h(px(32.))
                            .accessibility_label(label)
                            .child(
                                row()
                                    .w_full()
                                    .gap_3()
                                    .text_color(rgb(if selected { TEXT } else { 0xb1bac6 }))
                                    .child(
                                        Icon::new(section.icon())
                                            .with_size(px(15.))
                                            .text_color(rgb(if selected { BLUE } else { MUTED })),
                                    )
                                    .child(label),
                            ),
                    )
            }))
    }

    fn choice<Value: std::marker::Copy + Eq + 'static>(
        &self,
        cx: &Context<Self>,
        name: &'static str,
        selected: Value,
        choices: &'static [(Value, &'static str)],
        change: impl Fn(Value) -> Intent + 'static,
    ) -> AnyElement {
        let weak = cx.weak_entity();
        let label = choices
            .iter()
            .find(|(value, _)| *value == selected)
            .expect("current setting must be a menu choice")
            .1;
        Button::new(name)
            .tab_stop(true)
            .w(px(158.))
            .accessibility_label(format!("{name}: {label}"))
            .child(
                row().w_full().justify_between().child(label).child(
                    Icon::new(assets::IconName::ChevronsUpDown)
                        .with_size(px(14.))
                        .text_color(rgb(MUTED)),
                ),
            )
            .disabled(self.pending.is_some())
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, &(value, label)| {
                    menu.item(
                        menu_item(weak.clone(), label, change(value)).checked(value == selected),
                    )
                })
            })
            .into_any_element()
    }

    fn toggle(
        &self,
        cx: &Context<Self>,
        label: &'static str,
        enabled: bool,
        intent: Intent,
    ) -> Switch {
        Switch::new(label)
            .accessibility_label(label)
            .checked(enabled)
            .color(rgb(0x4386bf))
            .disabled(self.pending.is_some())
            .on_change(
                cx.listener(move |view, _, window, cx| view.handle(intent.clone(), window, cx)),
            )
    }

    fn update_setting(&self, cx: &Context<Self>) -> Setting {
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
            Ready(download) if self.any_active() => format!(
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
                    .disabled(self.any_active() || self.pending.is_some()),
            ),
            _ => None,
        };
        let controls = row()
            .when(matches!(self.updates, Ready(_)), |row| {
                row.child(button(cx, "Discard", DiscardUpdate).ghost())
            })
            .children(action);
        let mut setting = Setting::new(
            "Dev Orchestrator",
            format!("Version {VERSION} · {status}"),
            controls,
        )
        .keywords("check download install");
        setting.error = matches!(self.updates, Failed(_));
        setting
    }

    fn shortcut(&self, action: &'static str, keys: &'static str) -> Setting {
        Setting::new(
            action,
            "",
            div()
                .font_family(self.mono_font)
                .text_size(px(12.))
                .bg(rgb(PANEL))
                .rounded_sm()
                .border_1()
                .border_color(rgb(BORDER))
                .px_2()
                .py_1()
                .child(keys),
        )
        .keywords(keys)
    }

    fn settings_groups(
        &self,
        section: SettingsSection,
        cx: &Context<Self>,
    ) -> Vec<(&'static str, Vec<Setting>)> {
        use SettingsSection::*;
        let settings = self.preferences;
        match section {
            General => vec![
            (
                "Window behavior",
                vec![
                    Setting::new(
                        "On startup",
                        "Choose the page to open. Services always start manually.",
                        self.choice(
                            cx,
                            "Startup page",
                            self.startup_page,
                            &[
                                (StartupPage::Welcome, "Welcome"),
                                (StartupPage::LastProject, "Last project"),
                            ],
                            SetStartupPage,
                        ),
                    )
                    .keywords("welcome last project"),
                    Setting::new(
                        "On close",
                        "Choose what happens to running services when you close the window.",
                        self.choice(
                            cx,
                            "On close",
                            settings.close,
                            &[
                                (CloseMode::Ask, "Ask every time"),
                                (CloseMode::Tray, "Minimize to tray"),
                                (CloseMode::Exit, "Stop all and exit"),
                            ],
                            move |close| SetPreferences(Preferences { close, ..settings }),
                        ),
                    )
                    .keywords("ask every time minimize to tray stop all and exit"),
                ],
            ),
            (
                "Notifications",
                vec![Setting::new(
                    "Background failure notifications",
                    "Show a Windows notification if a service fails while this window is in the background.",
                    self.toggle(
                        cx,
                        "Background failure notifications",
                        settings.notifications,
                        SetPreferences(Preferences {
                            notifications: !settings.notifications,
                            ..settings
                        }),
                    ),
                )],
            ),
            ],
            Services => vec![
            (
                "Dashboard",
                vec![
                    Setting::new(
                        "Compact rows",
                        "Hide service descriptions, folders and dependency details in this window.",
                        self.toggle(cx, "Compact rows", self.compact, Compact),
                    )
                    .keywords("appearance density"),
                    Setting::new(
                        "Resource monitor",
                        "Show CPU, memory and uptime for each service. Project totals include owned child processes.",
                        self.toggle(
                            cx,
                            "Resource monitor",
                            settings.resources,
                            SetPreferences(Preferences {
                                resources: !settings.resources,
                                ..settings
                            }),
                        ),
                    ),
                ],
            ),
            (
                "Workspace",
                vec![
                    Setting::new(
                        "Log history",
                        "Output stays in memory until either limit is reached.",
                        caption("1,000 lines / 512 KiB"),
                    ),
                    Setting::new(
                        "Service startup",
                        "Opening a project never starts its services.",
                        caption("Manual"),
                    ),
                    Setting::new(
                        "Readiness checks",
                        "Configure checks in the service editor. Running alone does not mean ready.",
                        caption("Optional per service"),
                    ),
                ],
            ),
            ],
            Shortcuts => {
                let (context, mut shortcuts) = if self.dashboard.is_some() {
                    ("Project workspace", vec![
                        self.shortcut("Add project", "Ctrl+O"),
                        self.shortcut("Search logs", "Ctrl+F"),
                        self.shortcut("Validate and save configuration", "Ctrl+S"),
                    ])
                } else {
                    ("Welcome", vec![
                        self.shortcut("Open folder", "Ctrl+O"),
                        self.shortcut("New configuration", "Ctrl+N"),
                        self.shortcut("Open recent project", "Ctrl+1–9"),
                    ])
                };
                shortcuts.push(self.shortcut("Workspace settings", "Ctrl+,"));
                shortcuts.push(self.shortcut("Command palette", "Ctrl+Shift+P"));
                vec![
                    (context, shortcuts),
                    ("In settings", vec![
                        self.shortcut("Search settings", "Ctrl+F"),
                        self.shortcut("Clear search or go back", "Esc"),
                    ]),
                ]
            }
            Updates => vec![(
                "Stable releases",
                vec![
                    self.update_setting(cx),
                    Setting::new(
                        "Release history",
                        "View release notes and previous versions on GitHub.",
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
                    ),
                ],
            ),
        ],
        }
    }

    pub(super) fn settings_view(&self, cx: &Context<Self>) -> Div {
        let query = self.settings_search.read(cx).value().trim().to_lowercase();
        let searching = !query.is_empty();
        let heading = if searching {
            "Search results"
        } else {
            self.settings_section.label()
        };
        let mut content = column().w_full().max_w(px(CONTENT_WIDTH)).gap_6().pb_6();
        let mut empty = true;
        for section in SettingsSection::ALL {
            if !searching && section != self.settings_section {
                continue;
            }
            for (group, mut settings) in self.settings_groups(section, cx) {
                if searching {
                    settings.retain(|setting| setting.matches(&query, section, group));
                }
                if settings.is_empty() {
                    continue;
                }
                empty = false;
                let label = if searching {
                    format!("{}  /  {group}", section.label())
                } else {
                    group.to_string()
                };
                content = content.child(
                    column()
                        .flex_shrink_0()
                        .child(
                            caption(label)
                                .font_family(self.mono_font)
                                .text_size(px(13.))
                                .pb_2()
                                .border_b_1()
                                .border_color(rgb(BORDER)),
                        )
                        .children(settings.into_iter().map(Setting::render)),
                );
            }
        }
        if empty {
            content = content.child(
                row()
                    .justify_between()
                    .child(caption("No settings match your search."))
                    .child(button(
                        cx,
                        "Clear search",
                        SelectSettings(self.settings_section),
                    )),
            );
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.settings_navigation(searching, cx))
            .child(
                column()
                    .flex_1()
                    .items_center()
                    .px_6()
                    .child(
                        row()
                            .w_full()
                            .max_w(px(CONTENT_WIDTH))
                            .py_5()
                            .flex_shrink_0()
                            .justify_between()
                            .child(title(heading))
                            .child(
                                button(cx, "Back", Show(Page::Home))
                                    .ghost()
                                    .icon(assets::IconName::ArrowLeft)
                                    .tooltip("Esc")
                                    .disabled(self.pending.is_some()),
                            ),
                    )
                    .child(
                        column()
                            .id(format!("settings-{heading}"))
                            .w_full()
                            .flex_1()
                            .items_center()
                            .overflow_y_scroll()
                            .child(content.flex_shrink_0()),
                    ),
            )
    }
}
