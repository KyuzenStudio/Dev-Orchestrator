use super::*;
use crate::form::{Field, FieldAction::*, ProjectForm, ServiceEdit, ServiceForm};
use gpui_kit::component::Selectable;

fn label(text: &'static str, required: bool) -> Div {
    row().gap_1().child(text).when(required, |row| {
        row.child(div().text_color(rgb(ERROR)).child("*"))
    })
}

fn field(name: &'static str, state: &Field, required: bool, busy: bool) -> Div {
    column()
        .flex_1()
        .gap_1()
        .child(label(name, required))
        .child(Input::new(state).disabled(busy))
}

impl Workspace {
    pub(super) fn project_form(&self, form: &ProjectForm, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let services = &form.document.services;
        column().flex_1().gap_4()
            .child(row().child(field("Project name", &form.name, true, busy)))
            .child(row().child(self.section_label("SERVICES"))
                .child(caption(format!("{} / 64", services.len())))
                .child(div().flex_1().h(px(1.)).bg(rgb(BORDER)))
                .child(button(cx,"Detect services",Detect).disabled(busy||services.len()>=64))
                .child(button(cx,"Templates",Templates).disabled(busy||services.len()>=64))
                .child(button(cx, "Add Service", OpenService(ServiceEdit::Add)).icon(IconName::Plus)
                    .disabled(busy || services.len() >= 64)))
            .child(column().flex_1().id("configured-services").overflow_y_scroll()
                .when(!self.suggestions.is_empty(),|area|area.child(column().gap_1().p_2().bg(rgb(PANEL)).flex_shrink_0()
                    .child(row().child(self.section_label("SUGGESTIONS")).child(caption("Review arguments and folders before saving.")).child(div().flex_1()).child(button(cx,"Hide",HideSuggestions).ghost()))
                    .children(self.suggestions.iter().enumerate().map(|(index,service)|row().child(div().w(px(140.)).child(service.name.clone())).child(caption(format!("{}  ·  {}  {:?}",service.cwd.as_deref().unwrap_or("."),service.program,service.args)).flex_1().truncate()).child(action_button(cx,("preset",index),Preset(index)).label("Review").disabled(busy))))))
                .when(services.is_empty(), |area| area.child(caption("Add at least one service to save this project.")))
                .children(services.iter().enumerate().map(|(index, item)| {
                    row().flex_shrink_0().py_3().border_b_1().border_color(rgb(BORDER))
                        .child(column().flex_1().gap_1()
                            .child(div().truncate().child(item.name.clone()))
                            .child(caption(format!("{}  ·  {}", item.id, item.program)).font_family(self.mono_font).truncate()))
                        .child(action_button(cx, ("duplicate-service", index), OpenService(ServiceEdit::Duplicate(index)))
                            .label("Duplicate").accessibility_label(format!("Duplicate {}", item.name))
                            .icon(IconName::Copy).ghost().disabled(busy || services.len() >= 64))
                        .child(action_button(cx, ("edit-service", index), OpenService(ServiceEdit::Edit(index)))
                            .label("Edit").accessibility_label(format!("Edit {}", item.name))
                            .icon(assets::IconName::Pencil).ghost().disabled(busy))
                })))
            .child(caption("* Required. Save writes the configuration. Changes require review before the next start."))
    }

    pub(super) fn service_view(
        &self,
        form: &ProjectForm,
        service: &ServiceForm,
        cx: &Context<Self>,
    ) -> Div {
        let busy = self.pending.is_some();
        let adding = service.mode.edit_index().is_none();
        let heading = match service.mode {
            ServiceEdit::Add => "Add Service",
            ServiceEdit::Edit(_) => "Edit service",
            ServiceEdit::Duplicate(_) => "Duplicate service",
        };
        let pair = |left: Div, right: Div| row().gap_4().flex_shrink_0().child(left).child(right);
        let action = |text, change| {
            button(cx, text, ChangeField(change))
                .icon(IconName::Plus)
                .disabled(busy)
        };
        let remove = |id, hint: &'static str, change| {
            action_button(cx, id, ChangeField(change))
                .icon(IconName::Close)
                .ghost()
                .accessibility_label(hint)
                .tooltip(hint)
                .disabled(busy)
        };
        let services = &form.document.services;
        column().flex_1().p_5().gap_3()
            .child(row().flex_shrink_0()
                .child(title(heading))
                .child(div().flex_1())
                .child(button(cx, "Cancel", CancelService).disabled(busy))
                .child(button(cx, if adding { "Add to draft" } else { "Apply changes" }, ApplyService)
                    .icon(IconName::Check).primary().disabled(busy)))
            .child(caption(if matches!(service.mode, ServiceEdit::Duplicate(_)) {
                "* Required. Review copied ports, arguments and environment variables before adding to the draft."
            } else {
                "* Required. Changes stay in the draft until you save the project."
            }))
            .child(column().flex_1().id("service-fields").overflow_y_scroll().gap_4()
                .child(pair(field("Service name", &service.name, true, busy), field("Service ID", &service.id, true, busy)))
                .child(pair(field("Program", &service.program, true, busy), field("Working directory", &service.directory, false, busy)))
                .child(column().flex_shrink_0().gap_2()
                    .child(row().child(self.section_label("ARGUMENTS"))
                        .child(div().flex_1().h(px(1.)).bg(rgb(BORDER)))
                        .child(action("Add argument", AddArgument)))
                    .child(caption("One argument per input, without shell quotes. For bun run dev, use bun as the program, then add run and dev separately."))
                    .children(service.args.iter().enumerate().map(|(index, input)| {
                        row().child(caption(format!("{}", index + 1)).w(px(24.)))
                            .child(div().flex_1().min_w_0().child(Input::new(input).disabled(busy)))
                            .child(remove(("remove-argument", index), "Remove argument", RemoveArgument(index)))
                    })))
                .when(services.len() > usize::from(!adding), |area| area.child(
                    column().flex_shrink_0().gap_2()
                        .child(self.section("START AFTER"))
                        .child(row().flex_wrap().children(services.iter().enumerate()
                            .filter(|(index, other)| !other.task && Some(*index) != service.mode.edit_index())
                            .map(|(index, other)| {
                                let checked = service.dependencies.contains(&other.id);
                                action_button(cx, ("dependency", index), ChangeField(ToggleDependency(other.id.clone())))
                                    .label(other.id.clone()).tooltip(other.name.clone()).selected(checked).toggled(checked)
                                    .when(checked, |button| button.icon(IconName::Check)).disabled(busy)
                            })))
                ))
                .child(pair(field("Description", &service.description, false, busy), field("Endpoint", &service.endpoint, false, busy)))
                .child(row().flex_shrink_0().child(button(cx, "Quick task", ChangeField(ToggleTask)).selected(service.task).toggled(service.task).disabled(busy))
                    .child(caption(if service.task {"Runs once, outside Start all. Clear profiles, readiness and retries."}else{"Long-running service. Enable Quick task for one-off commands."})))
                .child(pair(field("Run profiles (comma-separated)",&service.profiles,false,busy),field("Auto restart attempts (0–10)",&service.restarts,false,busy)))
                .child(row().flex_shrink_0().child(field("Readiness check (optional)",&service.readiness,false,busy)))
                .child(pair(field("Startup timeout (ms)", &service.startup, false, busy), field("Shutdown timeout (ms)", &service.shutdown, false, busy)))
                .child(column().flex_shrink_0().gap_2()
                    .child(row().child(self.section_label("ENVIRONMENT VARIABLES"))
                        .child(div().flex_1().h(px(1.)).bg(rgb(BORDER)))
                        .child(action("Add variable", AddVariable)))
                    .child(caption("Values are masked here but saved as plain text in the project file."))
                    .children(service.env.iter().enumerate().map(|(index, (key, value))| {
                        row().items_end().child(field("Variable name", key, true, busy))
                            .child(column().flex_1().gap_1().child(label("Value", false))
                                .child(Input::new(value).mask_toggle().disabled(busy)))
                            .child(remove(("remove-variable", index), "Remove variable", RemoveVariable(index)))
                    }))))
    }
}
