use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{CornerRadius, Frame, Margin, RichText, Ui};

use crate::content;
use crate::data::Loaded;
use crate::help;
use crate::jobs::{self, JobKind, Msg};
use crate::logic;
use crate::nav::Nav;
use crate::style;
use crate::theme;
use crate::treemap::{self, TreemapState};
use crate::ui::{side_panel, summary, topbar};
use crate::views::{blobs, dedup, files, prefetch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Treemap,
    Files,
    Blobs,
    Dedup,
    Prefetch,
}

impl Tab {
    const ALL: [(Tab, &'static str); 5] = [
        (Tab::Treemap, "Treemap"),
        (Tab::Files, "Files"),
        (Tab::Blobs, "Blobs"),
        (Tab::Dedup, "Dedup"),
        (Tab::Prefetch, "Prefetch"),
    ];
}

pub enum Startup {
    None,
    Demo,
    Open(PathBuf),
    Fetch(String),
}

struct Running {
    rx: Receiver<Msg>,
    status: String,
}

pub struct ExplorerApp {
    top: topbar::TopBar,
    loaded: Option<Loaded>,
    nav: Nav,
    tab: Tab,
    treemap: TreemapState,
    files: files::FilesState,
    content: content::State,
    running: Option<Running>,
    error: Option<String>,
    next_id: u64,
    details_open: bool,
    window_title: String,
}

impl ExplorerApp {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Startup) -> Self {
        style::apply(&cc.egui_ctx);
        let mut app = Self {
            top: topbar::TopBar::default(),
            loaded: None,
            nav: Nav::default(),
            tab: Tab::Treemap,
            treemap: TreemapState::default(),
            files: files::FilesState::default(),
            content: content::State::default(),
            running: None,
            error: None,
            next_id: 1,
            details_open: true,
            window_title: String::new(),
        };
        let ctx = cc.egui_ctx.clone();
        match startup {
            Startup::None => {}
            Startup::Demo => app.install(crate::demo::loaded()),
            Startup::Open(p) => app.start(&ctx, JobKind::Open(p)),
            Startup::Fetch(r) => {
                app.top.reference = r;
                app.start_fetch(&ctx);
            }
        }
        app
    }

    fn start(&mut self, ctx: &egui::Context, kind: JobKind) {
        let id = self.next_id;
        self.next_id += 1;
        self.error = None;
        self.running = Some(Running {
            rx: jobs::spawn(kind, id, ctx.clone()),
            status: "Starting…".into(),
        });
    }

    fn start_fetch(&mut self, ctx: &egui::Context) {
        let reference = self.top.reference.trim().to_string();
        if reference.is_empty() {
            self.error = Some("Enter an image reference first".into());
            return;
        }
        self.start(
            ctx,
            JobKind::Fetch {
                reference,
                platform: topbar::PLATFORMS[self.top.platform].into(),
            },
        );
    }

    fn install(&mut self, mut loaded: Loaded) {
        loaded.id = self.next_id;
        self.next_id += 1;
        self.nav = Nav::default();
        self.treemap.reset();
        self.files.reset();
        self.content.reset();
        self.loaded = Some(loaded);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(run) = &mut self.running else { return };
        let mut done = None;
        loop {
            match run.rx.try_recv() {
                Ok(Msg::Status(s)) => run.status = s,
                Ok(Msg::Done(r)) => {
                    done = Some(r);
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = Some(Err("background loader exited unexpectedly".into()));
                    break;
                }
            }
        }
        if let Some(r) = done {
            self.running = None;
            match r {
                Ok(l) => self.install(*l),
                Err(e) => self.error = Some(e),
            }
            ctx.request_repaint();
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(path) = dropped.into_iter().find_map(|f| f.path) {
            self.start(ctx, JobKind::Open(path));
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match &self.loaded {
            Some(l) => format!("Nydus Explorer — {}", l.image.title()),
            None => "Nydus Explorer".to_string(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    fn error_banner(&mut self, ui: &mut Ui) {
        let Some(err) = self.error.clone() else { return };
        Frame::new()
            .fill(theme::ERROR_BG)
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(err).color(theme::WARN)).wrap());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Dismiss").clicked() {
                            self.error = None;
                        }
                    });
                });
            });
        ui.add_space(4.0);
    }
}

impl eframe::App for ExplorerApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.handle_drops(&ctx);
        self.update_title(&ctx);

        help::glossary_window(&ctx, &mut self.top.show_help);

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            let status = self.running.as_ref().map(|r| r.status.as_str());
            match topbar::show(ui, &mut self.top, status) {
                Some(topbar::Action::Fetch) => self.start_fetch(&ctx),
                Some(topbar::Action::Open(p)) => self.start(&ctx, JobKind::Open(p)),
                None => {}
            }
            ui.add_space(6.0);
        });

        let Some(loaded) = self.loaded.take() else {
            egui::CentralPanel::default().show(ui, |ui| {
                self.error_banner(ui);
                ui.add_space(80.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Explore a Nydus image").size(26.0).strong());
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Fetch an image reference, open a .boot bootstrap, or drop one onto the window.",
                        )
                        .color(theme::TEXT_DIM),
                    );
                });
            });
            return;
        };

        egui::Panel::top("summary").show(ui, |ui| {
            ui.add_space(6.0);
            summary::show(ui, &loaded);
            ui.add_space(6.0);
        });

        side_panel::toggle_shortcut(&ctx, &mut self.details_open);
        let show_in_treemap = side_panel::side_panel(
            ui,
            &mut self.details_open,
            &loaded,
            &mut self.nav,
            &mut self.content,
        );

        self.content.process(&ctx, &loaded);

        let nav_before = self.nav.selected;
        egui::CentralPanel::default().show(ui, |ui| {
            self.error_banner(ui);
            ui.horizontal(|ui| {
                let mut intro = "";
                for (t, name) in Tab::ALL {
                    ui.selectable_value(&mut self.tab, t, name);
                    if t == self.tab {
                        intro = help::intro_text(name);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    help::info_sized(ui, intro, 460.0);
                });
            });
            ui.separator();
            match self.tab {
                Tab::Treemap => treemap::show(ui, &loaded, &mut self.treemap, &mut self.nav),
                Tab::Files => files::show(ui, &loaded, &mut self.files, &mut self.nav, &mut self.content),
                Tab::Blobs => blobs::show(ui, &loaded),
                Tab::Dedup => dedup::show(ui, &loaded, &mut self.nav),
                Tab::Prefetch => prefetch::show(ui, &loaded, &mut self.nav),
            }
        });

        if show_in_treemap {
            if let Some(sel) = self.nav.selected {
                self.nav.cwd = logic::parent_dir(&loaded.image, sel).unwrap_or(ne_model::ROOT);
                self.tab = Tab::Treemap;
            }
        } else if self.nav.selected != nav_before && self.tab != Tab::Files {
            if let Some(sel) = self.nav.selected {
                self.files.reveal(&loaded, sel);
            }
        }
        self.loaded = Some(loaded);
    }
}
