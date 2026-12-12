#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod core;

use eframe::egui;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Item {
    path: PathBuf,
    rel: PathBuf,
    rep: Option<core::Report>,
    status: String,
}

struct App {
    items: Arc<Mutex<Vec<Item>>>,
    out: Option<PathBuf>,
    o: core::Opts,
    overwrite: bool,
    sel: Option<usize>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    msg: String,
}

impl Default for App {
    fn default() -> Self {
        App {
            items: Arc::new(Mutex::new(vec![])),
            out: None,
            o: core::Opts::default(),
            overwrite: false,
            sel: None,
            done: Arc::new(AtomicUsize::new(0)),
            total: Arc::new(AtomicUsize::new(0)),
            msg: String::new(),
        }
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if p.extension().map(|x| x.eq_ignore_ascii_case("mp3")).unwrap_or(false) {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
                out.push((p.clone(), rel));
            }
        }
    }
}

fn safe(d: &[u8], name: &str, o: &core::Opts, make: bool) -> (core::Report, Option<Vec<u8>>) {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| core::process(d, name, o, make))).unwrap_or_else(|_| {
        let mut r = core::Report::default();
        r.bad = true;
        r.issues.push(('e', "Εσωτερικό σφάλμα κατά την ανάλυση του αρχείου".to_string()));
        (r, None)
    })
}

fn pool() -> rayon::ThreadPool {
    let n = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(2).saturating_sub(1).max(1);
    rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap()
}

impl App {
    fn busy(&self) -> bool {
        self.done.load(Relaxed) < self.total.load(Relaxed)
    }

    fn add(&mut self, files: Vec<(PathBuf, PathBuf)>) {
        let from = {
            let mut it = self.items.lock().unwrap();
            let from = it.len();
            for (path, rel) in files {
                it.push(Item { path, rel, rep: None, status: String::new() });
            }
            from
        };
        self.scan(from);
    }

    fn scan(&mut self, from: usize) {
        let items = self.items.clone();
        let o = self.o.clone();
        let list: Vec<(usize, PathBuf)> = items.lock().unwrap()[from..]
            .iter()
            .enumerate()
            .map(|(k, it)| (from + k, it.path.clone()))
            .collect();
        self.total.store(list.len(), Relaxed);
        self.done.store(0, Relaxed);
        let done = self.done.clone();
        std::thread::spawn(move || {
            pool().install(|| list.par_iter().for_each(|(i, p)| {
                let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                let rep = match std::fs::read(p) {
                    Ok(d) => safe(&d, &name, &o, false).0,
                    Err(e) => {
                        let mut r = core::Report::default();
                        r.bad = true;
                        r.issues.push(('e', format!("Δεν διαβάζεται: {}", e)));
                        r
                    }
                };
                items.lock().unwrap()[*i].rep = Some(rep);
                done.fetch_add(1, Relaxed);
            }));
        });
    }

    fn repair(&mut self) {
        if self.out.is_none() && !self.overwrite {
            self.msg = "Διάλεξε φάκελο αποθήκευσης ή τσέκαρε «Αντικατάσταση των πρωτότυπων».".into();
            return;
        }
        self.msg.clear();
        let items = self.items.clone();
        let o = self.o.clone();
        let out = if self.overwrite { None } else { self.out.clone() };
        let list: Vec<(usize, PathBuf, PathBuf, usize)> = items
            .lock()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, it)| (i, it.path.clone(), it.rel.clone(), it.rep.as_ref().map(|r| r.problems()).unwrap_or(0)))
            .collect();
        self.total.store(list.len(), Relaxed);
        self.done.store(0, Relaxed);
        let done = self.done.clone();
        std::thread::spawn(move || {
            pool().install(|| list.par_iter().for_each(|(i, path, rel, problems)| {
                let status = if o.only_bad && *problems == 0 {
                    "Παραλείφθηκε (χωρίς προβλήματα)".to_string()
                } else {
                    let name = path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                    match std::fs::read(path) {
                        Err(e) => format!("Σφάλμα ανάγνωσης: {}", e),
                        Ok(d) => match safe(&d, &name, &o, true).1 {
                            None => "Δεν επισκευάζεται".to_string(),
                            Some(bytes) => {
                                let res = match &out {
                                    Some(dir) => {
                                        let dest = dir.join(rel);
                                        if let Some(par) = dest.parent() { let _ = std::fs::create_dir_all(par); }
                                        std::fs::write(&dest, &bytes)
                                    }
                                    None => {
                                        let tmp = path.with_extension("mp3.tmp");
                                        std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, path))
                                    }
                                };
                                match res { Ok(_) => "Επισκευάστηκε".to_string(), Err(e) => format!("Σφάλμα εγγραφής: {}", e) }
                            }
                        },
                    }
                };
                items.lock().unwrap()[*i].status = status;
                done.fetch_add(1, Relaxed);
            }));
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        let busy = self.busy();
        if busy { ctx.request_repaint_after(Duration::from_millis(100)); }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("Προσθήκη αρχείων…")).clicked() {
                    if let Some(fs) = rfd::FileDialog::new().add_filter("MP3", &["mp3"]).pick_files() {
                        let v = fs.into_iter().map(|p| { let rel = PathBuf::from(p.file_name().unwrap_or_default()); (p, rel) }).collect();
                        self.add(v);
                    }
                }
                if ui.add_enabled(!busy, egui::Button::new("Προσθήκη φακέλου…")).clicked() {
                    if let Some(root) = rfd::FileDialog::new().pick_folder() {
                        let mut v = vec![];
                        walk(&root, &root, &mut v);
                        self.add(v);
                    }
                }
                if ui.button("Φάκελος αποθήκευσης…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() { self.out = Some(d); }
                }
                if ui.button("Καθαρισμός λίστας").clicked() && !busy {
                    self.items.lock().unwrap().clear();
                    self.sel = None;
                }
            });
            ui.label(match &self.out {
                Some(d) => format!("Αποθήκευση στο: {}", d.display()),
                None => "Δεν έχει επιλεγεί φάκελος αποθήκευσης.".to_string(),
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.o.v4, "ID3v2.4 (αλλιώς v2.3)");
                ui.checkbox(&mut self.o.greek, "Ελληνικά Windows-1253");
                ui.checkbox(&mut self.o.fix_gaps, "Αφαίρεση κατεστραμμένων τμημάτων ήχου");
                ui.checkbox(&mut self.o.trim, "Αφαίρεση ID3v1/APE/σκουπιδιών στο τέλος");
                ui.checkbox(&mut self.o.xing, "Xing/Info header");
                ui.checkbox(&mut self.o.keep_other, "Κράτα PRIV/GEOB…");
                ui.checkbox(&mut self.o.from_name, "Κενά tags από το όνομα αρχείου");
                ui.checkbox(&mut self.o.only_bad, "Μόνο όσα έχουν προβλήματα");
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.overwrite, "Αντικατάσταση των πρωτότυπων (προσοχή)");
                if ui.add_enabled(!busy, egui::Button::new("Επανανάλυση")).clicked() { self.scan(0); }
                if ui.add_enabled(!busy, egui::Button::new("Επισκευή όλων")).clicked() { self.repair(); }
                let (d, t) = (self.done.load(Relaxed), self.total.load(Relaxed));
                if t > 0 {
                    ui.add(egui::ProgressBar::new(d as f32 / t as f32).desired_width(240.0).text(format!("{}/{}", d, t)));
                }
                if !self.msg.is_empty() { ui.colored_label(egui::Color32::from_rgb(179, 38, 30), &self.msg); }
            });
            ui.add_space(6.0);
        });

        egui::SidePanel::left("list").resizable(true).default_width(440.0).show(ctx, |ui| {
            let n = self.items.lock().unwrap().len();
            ui.label(format!("{} αρχεία", n));
            let rh = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, rh, n, |ui, range| {
                let rows: Vec<(usize, String, Option<usize>, bool, String)> = {
                    let it = self.items.lock().unwrap();
                    range.map(|i| (i, it[i].rel.display().to_string(), it[i].rep.as_ref().map(|r| r.problems()), it[i].rep.as_ref().map(|r| r.bad).unwrap_or(false), it[i].status.clone())).collect()
                };
                for (i, name, pr, bad, st) in rows {
                    let col = if bad { egui::Color32::from_rgb(179, 38, 30) } else { match pr { None => egui::Color32::GRAY, Some(0) => egui::Color32::from_rgb(26, 127, 55), _ => egui::Color32::from_rgb(190, 120, 0) } };
                    ui.horizontal(|ui| {
                        ui.colored_label(col, "●");
                        let label = if st.is_empty() { name } else { format!("{}  —  {}", name, st) };
                        if ui.selectable_label(self.sel == Some(i), label).clicked() { self.sel = Some(i); }
                    });
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let data = self.sel.and_then(|i| {
                let it = self.items.lock().unwrap();
                it.get(i).and_then(|x| x.rep.clone().map(|r| (x.path.display().to_string(), r)))
            });
            match data {
                None => { ui.label("Διάλεξε ένα αρχείο από τη λίστα για να δεις τα προβλήματα και όλα τα tags του."); }
                Some((path, rep)) => {
                    ui.heading(path);
                    ui.separator();
                    for (l, t) in &rep.issues {
                        let c = match l { 'e' => egui::Color32::from_rgb(179, 38, 30), 'w' => egui::Color32::from_rgb(190, 120, 0), _ => egui::Color32::GRAY };
                        ui.colored_label(c, t);
                    }
                    ui.separator();
                    ui.label("Όλα τα tags:");
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new("frames").striped(true).num_columns(3).show(ui, |ui| {
                            ui.strong("Frame"); ui.strong("Bytes"); ui.strong("Τιμή"); ui.end_row();
                            for (id, sz, v) in &rep.frames {
                                ui.label(id);
                                ui.label(sz.to_string());
                                ui.label(v.chars().take(300).collect::<String>());
                                ui.end_row();
                            }
                        });
                    });
                }
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1150.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native("Επισκευή MP3", opts, Box::new(|_cc| Ok(Box::new(App::default()))))
}
