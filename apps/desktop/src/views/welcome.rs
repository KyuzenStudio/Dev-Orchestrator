use super::*;

impl Workspace {
    pub(super) fn welcome(&self, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let header = row()
            .justify_center()
            .gap_3()
            .mb_3()
            .child(img(LOGO.clone()).size(px(52.)))
            .child(
                column()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(21.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Dev Orchestrator"),
                    )
                    .child(
                        caption(concat!("Version ", env!("CARGO_PKG_VERSION")))
                            .font_family(self.mono_font),
                    ),
            );

        let actions = [
            ("Open folder", IconName::FolderOpen, "Ctrl+O", Choose(false)),
            ("New configuration", IconName::Plus, "Ctrl+N", Choose(true)),
            (
                "Settings",
                IconName::Settings,
                "Ctrl+,",
                Show(Page::Settings),
            ),
        ];
        let start =
            column()
                .child(self.section("GET STARTED").mb_2())
                .children(actions.into_iter().map(|(label, icon, shortcut, intent)| {
                    action_button(cx, label, intent)
                        .ghost()
                        .w_full()
                        .h(px(34.))
                        .disabled(busy)
                        .accessibility_label(label)
                        .child(self.launch_row(icon, label, shortcut.into()))
                }));

        let projects = column()
            .max_h(px(190.))
            .id("recent-projects")
            .overflow_y_scroll()
            .children(self.projects.iter().enumerate().map(|(index, entry)| {
                let shortcut = if index < 9 {
                    format!("Ctrl+{}", index + 1)
                } else {
                    String::new()
                };
                let path = entry.root.display().to_string();
                let icon = if entry.pinned {
                    assets::IconName::Pin
                } else {
                    assets::IconName::Folder
                };
                let item = self.launch_row(icon, &entry.name, shortcut);
                row()
                    .id(("recent", index))
                    .flex_shrink_0()
                    .child(
                        action_button(cx, ("open-recent", index), Open(entry.root.clone()))
                            .ghost()
                            .w_full()
                            .h(px(34.))
                            .disabled(busy)
                            .accessibility_label(format!("Open {}", entry.name))
                            .tooltip(path)
                            .child(item),
                    )
                    .context_menu(self.project_menu(index, cx))
            }));
        let recent = column()
            .child(self.section("RECENT PROJECTS").mb_2())
            .when_some(self.pending, |area, status| {
                area.child(caption(format!("{status}…")).px_2())
            })
            .when(!busy && self.projects.is_empty(), |area| {
                area.child(caption("No recent projects").px_2().py_1())
            })
            .child(projects);
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .bg(rgb(BASE))
            .child(
                column()
                    .w(px(464.))
                    .gap_6()
                    .child(header)
                    .child(start)
                    .child(recent),
            )
    }
}
