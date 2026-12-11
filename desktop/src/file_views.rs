//! Virtualized read-only file and search views.
use super::Desktop;
use arctarust::{explorer::Kind, search::Filter};
use eframe::egui;
use std::path::PathBuf;

impl Desktop {
    pub fn explorer(&mut self, ui: &mut egui::Ui) {
        ui.heading("File Explorer");
        ui.label("Read-only browsing within a selected directory.");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.root);
            if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Select folder")).clicked() {
                let result = self.workspace.request_root(PathBuf::from(self.root.trim()));
                self.report(result);
            }
        });
        let mut navigate = None;
        if let Some(nav) = self.workspace.navigator() {
            ui.label(nav.current().to_string_lossy());
            if let Ok(relative) = nav.current().strip_prefix(nav.root()) {
                if let Some(parent) = relative.parent() {
                    if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Up")).clicked() {
                        navigate = Some(parent.to_path_buf());
                    }
                }
            }
            if let Some(listing) = self.workspace.listing() {
                ui.label(format!("{} entries | {} skipped{}", listing.entries.len(), listing.skipped, if listing.limited { " | partial" } else { "" }));
                egui::ScrollArea::vertical().id_salt(("files", nav.current())).show_rows(ui, 32.0, listing.entries.len(), |ui, range| {
                    for entry in &listing.entries[range] {
                        ui.horizontal(|ui| {
                            ui.set_min_height(32.0);
                            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                            if entry.kind == Kind::Directory {
                                if ui.add_enabled(!self.workspace.busy(), egui::Button::new(name.as_ref()).truncate()).clicked() {
                                    if let Ok(relative) = entry.path.strip_prefix(nav.root()) { navigate = Some(relative.to_path_buf()); }
                                }
                            } else {
                                ui.add(egui::Label::new(name.as_ref()).truncate()).on_hover_text(name.as_ref());
                            }
                            ui.label(format!("{:?}", entry.kind));
                            if let Some(bytes) = entry.bytes { ui.label(format!("{bytes} B")); }
                        });
                    }
                });
            }
        }
        if let Some(path) = navigate {
            let result = self.workspace.request_browse(path);
            self.report(result);
        }
    }
    pub fn search(&mut self, ui: &mut egui::Ui) {
        ui.heading("Search");
        ui.label("Search file metadata within the selected root.");
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.query);
            ui.label("Extension");
            ui.text_edit_singleline(&mut self.extension);
        });
        if ui.add_enabled(!self.workspace.busy(), egui::Button::new("Search")).clicked() {
            let filter = Filter { name: self.query.clone(), ext: (!self.extension.trim().is_empty()).then(|| self.extension.trim().to_owned()), ..Default::default() };
            let result = self.workspace.start_search(filter);
            self.report(result);
        }
        if let Some(results) = self.workspace.results() {
            ui.label(format!("{} results | {} examined | {} skipped{}", results.records.len(), results.examined, results.skipped, if results.limited || results.cancelled || results.timed_out { " | partial" } else { "" }));
            egui::ScrollArea::vertical().id_salt("search-results").show_rows(ui, 28.0, results.records.len(), |ui, range| {
                for record in &results.records[range] {
                    let label = format!("{} · {} B", record.relative.display(), record.bytes);
                    ui.add_sized([ui.available_width(), 28.0], egui::Label::new(&label).truncate()).on_hover_text(label);
                }
            });
        }
    }
}
