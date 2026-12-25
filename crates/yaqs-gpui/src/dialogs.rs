//! Add servers, Settings and the bulk edit. Ported from AddDialog.tsx,
//! Settings.tsx and BulkEdit.tsx, styled after .add, .settings and .bulkedit.

use crate::app::{UpdateOutcome, Yaqs};
use crate::i18n::{self, t};
use crate::model::*;
use crate::model::View;
use crate::overlay::{choice, dialog_footer, Choice, TagBox};
use crate::theme::*;
use crate::ui::{self, MONO};
use crate::update::channel_for;
use futures::StreamExt;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashSet;
use yaqs_core::poller::ServerResult;

pub enum Dialog {
    Add(AddDialog),
    Settings(SettingsDialog),
    Bulk(BulkDialog),
}

struct Found {
    r: ServerResult,
    pick: bool,
    exists: bool,
}

struct FoundGroup {
    input: String,
    host: Option<String>,
    scan: bool,
    error: Option<String>,
    found: Vec<Found>,
}

pub struct AddDialog {
    text: Entity<TextareaState>,
    tags: Entity<InputState>,
    category: String,
    /// How many lines are done, out of how many, while looking.
    looking: Option<(usize, usize)>,
    groups: Option<Vec<FoundGroup>>,
    _task: Option<Task<()>>,
}

pub struct SettingsDialog {
    key: Entity<InputState>,
    show_key: bool,
    replace: bool,
    pub message: String,
    checking: bool,
    update_msg: &'static str,
    _sub: Subscription,
}

impl SettingsDialog {
    /// Sets the placeholder in the current language.
    pub fn relabel(&self, window: &mut Window, cx: &mut App) {
        self.key.update(cx, |s, cx| s.set_placeholder(t().br_key_ph, window, cx));
    }
}

pub struct BulkDialog {
    addrs: Vec<String>,
    change: BulkChange,
    alias: Entity<InputState>,
    reserved: Entity<InputState>,
    notes: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

/// An input that only takes whole numbers, up to `digits` long.
pub fn number_input(value: Option<u32>, digits: usize, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .validate(move |s, _| s.len() <= digits && s.chars().all(|c| c.is_ascii_digit()))
            .default_value(value.map(|v| v.to_string()).unwrap_or_default())
    })
}

/// One address per line; semicolons and wide gaps separate too.
fn split_lines(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.split(['\n', '\r', ';'])
        .flat_map(|l| l.split("  "))
        .flat_map(|l| l.split('\t'))
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && seen.insert(l.clone()))
        .collect()
}

fn explain(err: &str) -> String {
    let t = t();
    if err.contains("not allowed") {
        t.add_err_not_allowed.into()
    } else if err.contains("not found") {
        t.add_err_not_found.into()
    } else if err.contains("invalid") {
        t.add_err_invalid.into()
    } else {
        err.into()
    }
}

/// The value every server shares, or None when they differ.
fn common<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

impl Yaqs {
    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self.tag_inputs.remove(&TagBox::Bulk);
        cx.notify();
    }

    pub fn render_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match self.dialog.as_ref()? {
            Dialog::Add(_) => self.render_add(window, cx),
            Dialog::Settings(_) => self.render_settings(window, cx),
            Dialog::Bulk(_) => self.render_bulk(window, cx),
        })
    }

    // Add servers

    pub fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.new(|cx| TextareaState::new(window, cx).placeholder(t().add_placeholder).rows(6));
        text.update(cx, |s, cx| s.focus(window, cx));
        let tags = cx.new(|cx| InputState::new(window, cx).placeholder(t().add_tags_ph));
        let category = match &self.state.view {
            View::Category { id } => id.clone(),
            _ => self.state.categories.first().map(|c| c.id.clone()).unwrap_or_default(),
        };
        self.dialog = Some(Dialog::Add(AddDialog { text, tags, category, looking: None, groups: None, _task: None }));
        cx.notify();
    }

    fn add_dialog(&mut self) -> Option<&mut AddDialog> {
        match &mut self.dialog {
            Some(Dialog::Add(d)) => Some(d),
            _ => None,
        }
    }

    /// Resolves every line, a few at a time: each IP-only line scans dozens of
    /// ports.
    fn find_servers(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let Some(d) = self.add_dialog() else { return };
        let lines = split_lines(&d.text.read(cx).value());
        if lines.is_empty() || d.looking.is_some() {
            return;
        }
        let n = lines.len();
        d.looking = Some((0, n));
        d._task = Some(cx.spawn(async move |this, cx| {
            let jobs = lines.into_iter().enumerate().map(|(i, line)| {
                let job = backend.discover(line.clone());
                async move { (i, line, job.await) }
            });
            let mut jobs = futures::stream::iter(jobs).buffer_unordered(3);
            let mut out = Vec::with_capacity(n);
            while let Some((i, line, res)) = jobs.next().await {
                let _ = this.update(cx, |this, cx| {
                    let group = match res {
                        Err(e) => FoundGroup { input: line, host: None, scan: false, error: Some(explain(&e)), found: vec![] },
                        Ok(res) => FoundGroup {
                            input: line,
                            host: res.host,
                            scan: res.scan,
                            error: res.error.as_deref().map(explain),
                            found: res
                                .servers
                                .into_iter()
                                .map(|r| {
                                    let exists = this.state.server(&r.addr).is_some();
                                    Found { r, exists, pick: !exists }
                                })
                                .collect(),
                        },
                    };
                    out.push((i, group));
                    if let Some(d) = this.add_dialog() {
                        d.looking = Some((out.len(), n));
                    }
                    cx.notify();
                });
            }
            out.sort_by_key(|(i, _)| *i);
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.add_dialog() {
                    d.groups = Some(out.into_iter().map(|(_, g)| g).collect());
                    d.looking = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn add_picked(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.add_dialog() else { return };
        let picked: Vec<_> = d
            .groups
            .iter()
            .flatten()
            .flat_map(|g| g.found.iter().filter(|f| f.pick).map(|f| (f.r.addr.clone(), g.host.clone())))
            .collect();
        let category = Some(d.category.clone()).filter(|c| !c.is_empty());
        let tags: Vec<String> = d.tags.read(cx).value().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        self.state.add_servers(picked, category, &tags);
        self.close_dialog(cx);
        self.changed(cx);
    }

    fn render_add(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let choices = self.category_choices();
        let Some(Dialog::Add(d)) = &self.dialog else { unreachable!() };
        let label = |s: &'static str| div().text_size(px(13.5)).text_color(c(DIM)).child(s);
        let first: AnyElement = match &d.groups {
            None => v_flex()
                .gap(px(6.))
                .child(v_flex().gap(px(4.)).child(label(t.add_addresses)).child(ui::textarea(&d.text, 132.).font_family(MONO).text_size(px(13.))))
                .child(div().text_size(px(12.5)).text_color(c(FAINT)).child(t.add_hint))
                .into_any_element(),
            Some(groups) => v_flex().id("review").gap(px(14.)).max_h(window.viewport_size().height * 0.5).overflow_y_scroll().children(groups.iter().enumerate().map(|(gi, g)| {
                let bad = |s: String| div().text_size(px(13.5)).text_color(c(BAD)).child(s);
                let head = h_flex()
                    .mb(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().font_family(MONO).text_size(px(12.3)).child(g.input.clone()))
                    .when(g.scan && g.error.is_none(), |d| {
                        d.child(div().ml(px(4.)).text_color(c(FAINT)).child((t.add_found)(g.found.len()).trim().to_string()))
                    });
                let body = if let Some(e) = &g.error {
                    bad(e.clone()).into_any_element()
                } else if g.found.is_empty() {
                    bad((t.add_none_found)(&g.input)).into_any_element()
                } else {
                    v_flex().gap(px(2.)).children(g.found.iter().enumerate().map(|(fi, f)| render_found(gi, fi, f, cx))).into_any_element()
                };
                v_flex().child(head).child(body)
            })).into_any_element(),
        };
        let category = d.category.clone();
        let tags = d.tags.clone();
        let (picked, looking, reviewing) = (d.groups.iter().flatten().flat_map(|g| &g.found).filter(|f| f.pick).count(), d.looking, d.groups.is_some());
        let empty = d.text.read(cx).value().trim().is_empty();
        let select = self.select_box("add-category", &category, choices, cx, |this, v, _, cx| {
            if let Some(d) = this.add_dialog() {
                d.category = v;
            }
            cx.notify();
        });
        let body = v_flex().child(first).child(
            h_flex()
                .mt(px(14.))
                .gap(px(12.))
                .child(v_flex().flex_1().gap(px(4.)).child(label(t.add_category)).child(select.w_full()))
                .child(v_flex().flex_1().gap(px(4.)).child(label(t.add_tags)).child(ui::field().w_full().child(ui::input(&tags)))),
        );
        let buttons = if reviewing {
            dialog_footer()
                .child(ui::btn("add-back", t.back).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(d) = this.add_dialog() {
                        d.groups = None;
                    }
                    cx.notify();
                })))
                .child(
                    ui::disabled(ui::btn_primary("add-ok", (t.add_add_n)(picked)), picked == 0)
                        .when(picked > 0, |b| b.on_click(cx.listener(|this, _, _, cx| this.add_picked(cx)))),
                )
        } else {
            let text = looking.map_or(t.add_find.into(), |(p, n)| (t.add_looking)(p, n));
            let off = looking.is_some() || empty;
            dialog_footer()
                .child(ui::btn("add-cancel", t.cancel).on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))))
                .child(ui::disabled(ui::btn_primary("add-find", text), off).when(!off, |b| b.on_click(cx.listener(|this, _, _, cx| this.find_servers(cx)))))
        };
        self.dialog_frame(t.add_title.into(), true, body, buttons, window, cx)
    }

    // Settings

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.state.settings.steam_key.clone();
        let key = cx.new(|cx| InputState::new(window, cx).placeholder(t().br_key_ph).default_value(value).masked(true));
        let sub = cx.subscribe(&key, |this, input, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.state.settings.steam_key = input.read(cx).value().trim().to_string();
                this.changed(cx);
            }
        });
        self.dialog = Some(Dialog::Settings(SettingsDialog {
            key,
            show_key: false,
            replace: false,
            message: String::new(),
            checking: false,
            update_msg: "",
            _sub: sub,
        }));
        cx.notify();
    }

    fn settings_dialog(&mut self) -> Option<&mut SettingsDialog> {
        match &mut self.dialog {
            Some(Dialog::Settings(d)) => Some(d),
            _ => None,
        }
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        let check = self.update_now(true, cx);
        let Some(d) = self.settings_dialog() else { return };
        d.checking = true;
        d.update_msg = "";
        cx.spawn(async move |this, cx| {
            let out = check.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(d) = this.settings_dialog() {
                    d.checking = false;
                    d.update_msg = match out {
                        UpdateOutcome::Latest => t().up_latest,
                        UpdateOutcome::Failed => t().up_failed,
                        UpdateOutcome::Installing => "",
                    };
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let st = self.state.settings.clone();
        let (busiest, every) = self.state.busiest_ip();
        let Some(Dialog::Settings(d)) = &self.dialog else { unreachable!() };
        let (key, show_key, replace, message, checking, update_msg) = (d.key.clone(), d.show_key, d.replace, d.message.clone(), d.checking, d.update_msg);

        let half = || v_flex().flex_1().min_w_0();
        let head = |s: &'static str| ui::heading(16., s).mb(px(8.));
        let note = |s: String, color: u32| ui::para(s, color).mt(px(8.)).text_size(px(13.5));
        let line = || h_flex().flex_wrap().gap(px(12.));

        let langs = std::iter::once(choice("auto", t.lang_auto)).chain(i18n::LANGUAGES.map(|(id, name)| choice(id, name))).collect();
        let lang = self.select_box("st-lang", &st.lang, langs, cx, |this, v, window, cx| this.set_language(&v, window, cx));

        let intervals: Vec<Choice> = [1., 2., 3., 5., 10., 30., 60.]
            .iter()
            .map(|s: &f64| choice(s, if *s < 60. { (t.st_seconds)(*s as usize) } else { (t.st_minutes)((*s / 60.) as usize) }))
            .collect();
        let interval = self.select_box("st-interval", &st.interval.to_string(), intervals, cx, |this, v, _, cx| {
            this.state.settings.interval = v.parse().unwrap_or(2.);
            this.changed(cx);
        });
        let rates = [1, 2, 3, 5, 10, 20].iter().map(|n| choice(n, n.to_string())).chain([choice(0, t.st_rate_none)]).collect();
        let rate = self.select_box("st-rate", &st.query_rate.to_string(), rates, cx, |this, v, _, cx| {
            this.state.settings.query_rate = v.parse().unwrap_or(5.);
            this.backend.limiter.set_rate(this.state.settings.query_rate.clamp(0., 1000.));
            this.changed(cx);
        });

        let density = |id: &'static str, text: &'static str| {
            ui::radio(id, st.density == id, text).on_click(cx.listener(move |this, _, _, cx| {
                this.state.settings.density = id.into();
                this.changed(cx);
            }))
        };
        let columns = [
            ("status", t.col_status),
            ("lock", t.col_password),
            ("vac", t.col_vac),
            ("addr", t.col_address),
            ("map", t.col_map),
            ("players", t.col_players),
            ("ping", t.col_ping),
            ("game", t.col_game),
            ("tags", t.col_tags),
            ("updated", t.col_last_update),
        ];
        let column = |(k, text): (&'static str, &'static str)| {
            ui::check(SharedString::from(format!("col-{k}")), st.columns.iter().any(|x| x == k), text).w(relative(0.5)).on_click(cx.listener(move |this, _, _, cx| {
                let cols = &mut this.state.settings.columns;
                match cols.iter().position(|x| x == k) {
                    Some(i) => {
                        cols.remove(i);
                    }
                    None => cols.push(k.into()),
                }
                this.changed(cx);
            }))
        };
        let table = v_flex()
            .child(head(t.st_table))
            .child(line().child(density("compact", t.st_compact)).child(density("comfortable", t.st_comfortable)))
            .child(h_flex().flex_wrap().mt(px(10.)).gap_y(px(4.)).text_size(px(13.5)).children(columns.map(column)));

        let auto = if channel_for("auto") == "beta" { t.up_beta } else { t.up_stable };
        let channels = vec![choice("auto", (t.up_auto)(auto)), choice("stable", t.up_stable), choice("beta", t.up_beta)];
        let channel = self.select_box("st-channel", &st.update_channel, channels, cx, |this, v, _, cx| {
            this.state.settings.update_channel = v;
            this.changed(cx);
        });
        let updates = v_flex()
            .child(head(t.up_title))
            .child(div().text_size(px(13.5)).text_color(c(DIM)).child((t.up_version)(crate::paths::VERSION)))
            .child(
                line()
                    .mt(px(8.))
                    .child(h_flex().gap(px(6.)).child(t.up_channel).child(channel.w(px(190.))))
                    .child(
                        ui::disabled(ui::btn("st-check", if checking { t.up_checking } else { t.up_check }), checking)
                            .when(!checking, |b| b.on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)))),
                    )
                    .when(!update_msg.is_empty(), |d| d.child(div().text_color(c(OK)).child(update_msg))),
            )
            .child(note(t.up_help.into(), FAINT));

        let steam = v_flex().child(head(t.st_steam)).child(div().max_w(px(520.)).text_size(px(13.5)).text_color(c(DIM)).child(t.st_steam_help)).child(
            line().mt(px(8.)).child(ui::field().w(px(340.)).font_family(MONO).text_size(px(12.3)).child(ui::input(&key))).child(
                ui::btn_ghost("st-show", if show_key { t.st_hide } else { t.st_show }).on_click(cx.listener(|this, _, window, cx| {
                    if let Some(d) = this.settings_dialog() {
                        d.show_key = !d.show_key;
                        let (key, masked) = (d.key.clone(), !d.show_key);
                        key.update(cx, |s, cx| s.set_masked(masked, window, cx));
                    }
                    cx.notify();
                })),
            ),
        );

        let data = v_flex()
            .child(head(t.st_data))
            .child(div().max_w(px(520.)).text_size(px(13.5)).text_color(c(DIM)).child(t.st_data_help))
            .when(!self.storage_ok, |d| d.child(note(t.st_save_failed.into(), WARN)))
            .child(
                line()
                    .mt(px(8.))
                    .child(ui::btn("st-export", t.st_export).on_click(cx.listener(|this, _, _, cx| {
                        let msg = this.export_list();
                        if let Some(d) = this.settings_dialog() {
                            d.message = msg;
                        }
                        cx.notify();
                    })))
                    .child(ui::btn("st-import", t.st_import).on_click(cx.listener(move |this, _, window, cx| this.import_list(replace, window, cx))))
                    .child(ui::check("st-replace", replace, t.st_replace).on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = this.settings_dialog() {
                            d.replace = !d.replace;
                        }
                        cx.notify();
                    }))),
            )
            .when(!message.is_empty(), |d| d.child(note(message, OK)));

        let body = v_flex()
            .gap(px(20.))
            .child(
                h_flex()
                    .items_start()
                    .gap(px(28.))
                    .child(half().child(head(t.st_language)).child(lang.w(px(200.))))
                    .child(
                        half()
                            .child(head(t.st_refresh))
                            .child(h_flex().flex_wrap().gap(px(6.)).child(t.st_query_every).child(interval.w(px(120.))))
                            .child(note(t.st_refresh_help.into(), FAINT))
                            .child(h_flex().flex_wrap().mt(px(8.)).gap(px(6.)).child(t.st_rate).child(rate.w(px(100.))))
                            .child(note(t.st_rate_help.into(), FAINT))
                            .when(every as f64 > st.interval, |d| d.child(note((t.st_rate_effect)(busiest, every as usize), WARN))),
                    ),
            )
            .child(table)
            .child(updates)
            .child(steam)
            .child(data);
        let buttons = dialog_footer().child(ui::btn_primary("st-done", t.done).on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))));
        self.dialog_frame(t.st_title.into(), true, body, buttons, window, cx)
    }

    // Bulk edit

    pub fn open_bulk(&mut self, addrs: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let servers: Vec<&SavedServer> = addrs.iter().filter_map(|a| self.state.server(a)).collect();
        let Some(first) = servers.first() else { return };
        let was_alias = first.alias.clone().unwrap_or_default();
        let same = common(servers.iter().map(|s| s.reserved.unwrap_or(0)));
        let alias = cx.new(|cx| InputState::new(window, cx).placeholder(t().dt_alias_ph).default_value(was_alias.clone()));
        let reserved = number_input(None, 2, window, cx);
        reserved.update(cx, |s, cx| s.set_placeholder(same.map_or(t().be_mixed.to_string(), |n| n.to_string()), window, cx));
        let notes = cx.new(|cx| TextareaState::new(window, cx).placeholder(t().be_notes_ph).rows(2));
        let changed = |ev: &InputEvent| matches!(ev, InputEvent::Change);
        let subs = vec![
            cx.subscribe(&alias, move |this, i, ev: &InputEvent, cx| {
                if let (true, Some(d)) = (changed(ev), this.bulk_dialog()) {
                    let v = i.read(cx).value().to_string();
                    d.change.alias = (v != was_alias).then_some(v);
                    cx.notify();
                }
            }),
            cx.subscribe(&reserved, move |this, i, ev: &InputEvent, cx| {
                if let (true, Some(d)) = (changed(ev), this.bulk_dialog()) {
                    d.change.reserved = i.read(cx).value().parse().ok().map(|n: u32| n.min(64));
                    cx.notify();
                }
            }),
            cx.subscribe(&notes, move |this, i, ev: &InputEvent, cx| {
                if let (true, Some(d)) = (changed(ev), this.bulk_dialog()) {
                    d.change.notes = Some(i.read(cx).value().to_string()).filter(|n| !n.trim().is_empty());
                    cx.notify();
                }
            }),
        ];
        self.tag_inputs.remove(&TagBox::Bulk);
        self.dialog = Some(Dialog::Bulk(BulkDialog { addrs, change: BulkChange::default(), alias, reserved, notes, _subs: subs }));
        cx.notify();
    }

    fn bulk_dialog(&mut self) -> Option<&mut BulkDialog> {
        match &mut self.dialog {
            Some(Dialog::Bulk(d)) => Some(d),
            _ => None,
        }
    }

    pub fn bulk_add_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        if let Some(d) = self.bulk_dialog() {
            let tags = &mut d.change.add_tags;
            if !tags.iter().any(|x| x.to_lowercase() == tag.to_lowercase()) {
                tags.push(tag);
            }
        }
        cx.notify();
    }

    fn render_bulk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const KEEP: &str = "__keep";
        let t = t();
        let Some(Dialog::Bulk(d)) = &self.dialog else { unreachable!() };
        let (change, alias, reserved, notes) = (d.change.clone(), d.alias.clone(), d.reserved.clone(), d.notes.clone());
        let servers: Vec<SavedServer> = d.addrs.iter().filter_map(|a| self.state.server(a)).cloned().collect();
        let n = servers.len();
        let keep = |v: Option<String>| v.map_or(t.be_keep_mixed.to_string(), |v| (t.be_keep)(&v));

        let category = common(servers.iter().map(|s| s.category.clone()));
        let category = category.map(|c| c.map_or(t.uncategorized.to_string(), |id| self.state.category_name(&id).unwrap_or("?").to_string()));
        let choices = std::iter::once(choice(KEEP, keep(category))).chain(self.category_choices()).collect();
        let now = change.category.as_ref().map_or(KEEP.to_string(), |c| c.clone().unwrap_or_default());
        let category = self.select_box("be-category", &now, choices, cx, |this, v, _, cx| {
            if let Some(d) = this.bulk_dialog() {
                d.change.category = (v != KEEP).then(|| Some(v).filter(|v| !v.is_empty()));
            }
            cx.notify();
        });
        let yes_no = |b: bool| if b { t.yes } else { t.no };
        let favorite = common(servers.iter().map(|s| s.favorite)).map(|f| yes_no(f).to_string());
        let choices = vec![choice(KEEP, keep(favorite)), choice("yes", t.yes), choice("no", t.no)];
        let now = change.favorite.map_or(KEEP, |f| if f { "yes" } else { "no" });
        let favorite = self.select_box("be-favorite", now, choices, cx, |this, v, _, cx| {
            if let Some(d) = this.bulk_dialog() {
                d.change.favorite = (v != KEEP).then_some(v == "yes");
            }
            cx.notify();
        });

        let row = |label: &'static str, v: AnyElement| {
            h_flex().gap(px(10.)).text_size(px(13.5)).child(div().w(px(110.)).flex_none().text_color(c(DIM)).child(label)).child(div().flex_1().min_w_0().child(v))
        };
        let mut counts: Vec<(String, usize)> = vec![];
        for tag in servers.iter().flat_map(|s| &s.tags) {
            match counts.iter_mut().find(|(x, _)| x == tag) {
                Some((_, k)) => *k += 1,
                None => counts.push((tag.clone(), 1)),
            }
        }
        let tag_box = self.tag_box(TagBox::Bulk, 110., 24., window, cx);
        let tags = h_flex()
            .flex_wrap()
            .gap(px(4.))
            .children(counts.into_iter().map(|(tag, k)| {
                let dropping = change.drop_tags.contains(&tag);
                let some = if k < n { format!(" {k}/{n}") } else { String::new() };
                div()
                    .id(SharedString::from(format!("be-tag-{tag}")))
                    .cursor_pointer()
                    .when(dropping, |d| d.opacity(0.45).line_through())
                    .tooltip(ui::tip(if dropping { t.be_will_remove } else { t.be_click_remove }))
                    .child(ui::chip(format!("{tag}{some} {}", if dropping { "↺" } else { "✕" }), self.state.tag_color(&tag)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = this.bulk_dialog() {
                            let drop = &mut d.change.drop_tags;
                            match drop.iter().position(|x| *x == tag) {
                                Some(i) => {
                                    drop.remove(i);
                                }
                                None => drop.push(tag.clone()),
                            }
                        }
                        cx.notify();
                    }))
            }))
            .children(change.add_tags.iter().cloned().map(|tag| {
                div()
                    .id(SharedString::from(format!("be-add-{tag}")))
                    .cursor_pointer()
                    .rounded_full()
                    .border_1()
                    .border_dashed()
                    .border_color(c(TEXT))
                    .tooltip(ui::tip(t.be_will_add))
                    .child(ui::chip(format!("+ {tag}"), self.state.tag_color(&tag)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = this.bulk_dialog() {
                            d.change.add_tags.retain(|x| *x != tag);
                        }
                        cx.notify();
                    }))
            }))
            .child(tag_box);

        let body = v_flex()
            .gap(px(12.))
            .map(|d| {
                if n > 1 {
                    d.child(div().text_size(px(13.)).text_color(c(FAINT)).child(t.be_intro))
                } else {
                    d.child(row(t.dt_alias, ui::field().w_full().child(ui::input(&alias)).into_any_element()))
                }
            })
            .child(row(t.dt_category, category.w_full().into_any_element()))
            .child(row(t.be_favorite, favorite.w_full().into_any_element()))
            .child(row(
                t.be_reserved,
                h_flex()
                    .gap(px(10.))
                    .text_size(px(12.5))
                    .child(ui::field().w(px(72.)).flex_none().child(ui::input(&reserved)))
                    .child(div().flex_1().min_w_0().text_color(c(FAINT)).child(t.be_reserved_help))
                    .into_any_element(),
            ))
            .child(row(t.dt_tags, tags.into_any_element()))
            .child(
                row(
                    t.dt_notes,
                    v_flex()
                        .gap(px(6.))
                        .child(ui::textarea(&notes, 52.).when(change.clear_notes, |d| d.opacity(0.5)))
                        .child(ui::check("be-clear", change.clear_notes, t.be_clear_notes).text_size(px(13.)).text_color(c(DIM)).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = this.bulk_dialog() {
                                d.change.clear_notes = !d.change.clear_notes;
                            }
                            cx.notify();
                        })))
                        .into_any_element(),
                )
                .items_start(),
            );
        let title = match servers.as_slice() {
            [s] => (t.be_title1)(s.alias.as_deref().unwrap_or(&s.addr)),
            _ => (t.be_title_n)(n),
        };
        let idle = change.is_empty();
        let buttons = dialog_footer().child(ui::btn("be-cancel", t.cancel).on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx)))).child(
            ui::disabled(ui::btn_primary("be-apply", if n == 1 { t.save.into() } else { (t.be_apply)(n) }), idle).when(!idle, |b| {
                b.on_click(cx.listener(|this, _, _, cx| {
                    if let Some(Dialog::Bulk(d)) = this.dialog.take() {
                        this.state.apply_bulk(&d.addrs, &d.change);
                    }
                    this.close_dialog(cx);
                    this.changed(cx);
                }))
            }),
        );
        self.dialog_frame(title, false, body, buttons, window, cx)
    }
}

fn render_found(gi: usize, fi: usize, f: &Found, cx: &mut Context<Yaqs>) -> impl IntoElement {
    let t = t();
    let info = f.r.info.as_ref().filter(|_| f.r.online);
    let faint = |s: String| div().text_color(c(FAINT)).child(s);
    let dim = |s: String| div().text_color(c(DIM)).child(s);
    let port = f.r.addr.rsplit(':').next().unwrap_or_default().to_string();
    h_flex()
        .id(SharedString::from(format!("found-{gi}-{fi}")))
        .justify_between()
        .gap(px(12.))
        .px(px(8.))
        .py(px(5.))
        .rounded(px(6.))
        .bg(c(BG_SUNK))
        .when(f.exists, |d| d.opacity(0.7))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(px(8.))
                .text_size(px(13.5))
                .child(ui::checkbox(f.pick))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(!f.r.online, |d| d.text_color(c(FAINT)))
                        .child(f.r.info.as_ref().map_or(t.add_no_reply.to_string(), |i| i.name.clone())),
                ),
        )
        .child(
            h_flex()
                .flex_none()
                .gap(px(10.))
                .text_size(px(12.5))
                .whitespace_nowrap()
                .map(|d| match info {
                    Some(i) => d
                        .child(dim(i.map.clone()))
                        .child(format!("{}/{}", i.players.saturating_sub(i.bots), i.max_players))
                        .child(dim(short_game(i.app_id, &i.folder, &i.game))),
                    None => d.child(faint(t.add_keep_checking.into())),
                })
                .child(faint(format!(":{port}")).font_family(MONO).text_size(px(11.)))
                .when(f.exists, |d| d.child(faint(t.add_in_list.into()))),
        )
        .when(!f.exists, |d| {
            d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.add_dialog().and_then(|d| d.groups.as_mut()).and_then(|g| g.get_mut(gi)).and_then(|g| g.found.get_mut(fi)) {
                    f.pick = !f.pick;
                }
                cx.notify();
            }))
        })
}

#[cfg(test)]
mod tests {
    use super::{common, split_lines};

    #[test]
    fn pasted_addresses_split_into_lines() {
        assert_eq!(split_lines(" 1.1.1.1 \n\n2.2.2.2:27015;3.3.3.3\r\n1.1.1.1\n4.4.4.4   5.5.5.5"), ["1.1.1.1", "2.2.2.2:27015", "3.3.3.3", "4.4.4.4", "5.5.5.5"]);
    }

    #[test]
    fn a_shared_value_or_none() {
        assert_eq!(common([1, 1].into_iter()), Some(1));
        assert_eq!(common([1, 2].into_iter()), None);
    }
}
