//! The window events, and what each one does.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Instant;

use dolf_render::FontSpec;
use dolf_session::Session;
use dolf_ui::chrome::theme::BG;
use dolf_ui::views::usage::{UsageLayout, draw_usage};
use dolf_ui::{NewSessionLayout, draw_new_session, padding_px};
use dolf_window::{App, Control, Window, WindowEvent};
use tracing::{info, warn};

use super::Terminal;
use super::fields::{FieldId, Laid};
use super::frame::{draw_and_present, merge, pane_draws, ui_layer_result};
use super::shared::{lock, with_session};
use super::tabs::Tab;

impl App for Terminal {
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
        let woke = matches!(event, WindowEvent::Wake);
        let typing_in = self.key_target();
        let control = self.dispatch(window, event);
        // The search bar closes if its pane lost the focus.
        let control = merge(control, self.check_search(window));
        // Whatever changed it (a click, a shortcut, the end of a shell), what the IME composes
        // was meant for the target left: confirmed later, it would go to the new one (S27).
        if self.key_target() != typing_in {
            window.cancel_composition();
        }
        // Any event may leave another pane in front, or change what its folder has.
        self.check_project();
        // Any event may have changed an agent deadline or the spinner (a key, a minimize, the
        // sidebar toggled, a wake with output).
        self.sync_deadline(woke);
        control
    }

    fn frame(&mut self, window: &Window) -> Control {
        // The run loop waited on the frame-latency waitable before this call exactly when
        // `frame_waitable` returned it (no event runs in between). That wait took the swap
        // chain's only frame token, which only a `Present` gives back.
        if self.frame_waitable().is_some() {
            self.frame_token = true;
        }
        if std::mem::take(&mut self.ime_area_due) {
            self.place_ime(window);
        }
        if self.minimized {
            return Control::Idle;
        }
        let pad = padding_px(self.dpi);
        let (dpi, focused) = (self.dpi, self.focused);
        let state = self.chrome_state();
        let overlay = self.overlay();
        let over = self.over_terminal();
        // New session's model; its layout is computed while drawing (it measures text).
        let view = self
            .tabs
            .active()
            .and_then(Tab::new_session)
            .map(|v| v.model(&self.chrome.agents, focused));
        // Agent usage's layout, with its scroll clamped; its summary was computed when the range
        // or the filter changed, never here.
        let pane = self.chrome.layout().pane;
        let usage_layout: Option<UsageLayout> = self
            .tabs
            .active_mut()
            .and_then(Tab::usage_mut)
            .map(|usage| usage.layout(pane));
        let Some(gfx) = self.gfx.as_mut() else {
            return self.recover(window);
        };
        let Some(tab) = self.tabs.active() else {
            return Control::Idle;
        };
        let usage = tab.usage().zip(usage_layout.as_ref());
        // A terminal's panes, or nothing for a view (its pane is drawn by the UI layer).
        let term = tab.terminal();
        let panes = term.map_or_else(Vec::new, |t| pane_draws(t, overlay.pane_focused, pad));
        let grid_drawn = !panes.is_empty();
        let layout = self.chrome.layout();
        let mut laid: Option<NewSessionLayout> = None;
        let prompt = tab
            .new_session()
            .map(|v| overlay.view(FieldId::Prompt, &v.prompt, v.prompt_laid.as_ref()));
        let mut fields = Laid::default();
        let result = draw_and_present(
            &mut self.frame_token,
            gfx,
            |gfx| {
                if grid_drawn {
                    gfx.renderer.draw_panes(&gfx.gpu, &gfx.surface, &panes)?;
                }
                // The chrome over the grid; the target is never cleared in between.
                let ui = gfx.ui.draw(&gfx.gpu, &gfx.surface, dpi, |c| {
                    if let Some(over) = &over {
                        over.draw(c);
                    }
                    if !grid_drawn {
                        // A view: no grid was drawn, so the UI layer covers the whole target.
                        c.fill_rect(layout.client, BG);
                        if let Some((model, prompt)) = view.as_ref().zip(prompt.as_ref()) {
                            let l = NewSessionLayout::compute(layout.pane, model, c);
                            fields.prompt = Some(draw_new_session(c, &l, model, prompt));
                            laid = Some(l);
                        }
                        if let Some((u, l)) = usage {
                            draw_usage(c, l, &u.summary, &u.data, &u.view);
                        }
                    }
                    let search = self.search.as_ref();
                    overlay.draw(c, layout, &state, &self.fields, search, &mut fields);
                });
                ui_layer_result(ui, grid_drawn, |err| gfx.is_lost(err))
            },
            |gfx| gfx.surface.present(),
        );
        if let (Some(l), Some(model)) = (laid, view)
            && let Some(v) = self.tabs.active_mut().and_then(Tab::new_session_mut)
        {
            v.drawn = Some((l, model));
        }
        self.keep_laid(window, fields);
        match result {
            Ok(()) => {
                self.needs_frame = false;
                self.recoveries = 0;
                self.publish_access(window, &state, &overlay);
                if let Some(metrics) = self.metrics.as_mut()
                    && let Err(err) = metrics
                        .on_present(Instant::now(), || dolf_platform::current_process_age().ok())
                {
                    warn!(kind = ?err.kind(), "metrics ready file not written");
                }
                Control::Idle
            }
            Err(err) => {
                self.on_render_error(&err);
                if self.gfx.is_none() {
                    self.recover(window)
                } else {
                    Control::Idle
                }
            }
        }
    }

    fn frame_waitable(&self) -> Option<isize> {
        // While minimised nothing is presented, and a token already taken must not be waited
        // for again: waiting would block until the next present, which never comes.
        if self.minimized || self.frame_token {
            return None;
        }
        // Fetched on every wait, so a recreated surface's handle is used at once.
        self.gfx.as_ref().map(|gfx| gfx.surface.waitable())
    }
}

impl Terminal {
    fn on_resize(&mut self, window: &Window, client_px: (u32, u32)) -> Control {
        self.minimized = false;
        let result = match &mut self.gfx {
            Some(gfx) => gfx.surface.resize(&gfx.gpu, client_px.0, client_px.1),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(window, client_px);
        self.redraw()
    }

    fn on_dpi(&mut self, window: &Window, dpi: u32) -> Control {
        self.dpi = dpi;
        self.ime_area_due = self
            .tabs
            .focused_pane()
            .is_some_and(|t| t.composition.is_some());
        let result = match &mut self.gfx {
            Some(gfx) => gfx
                .renderer
                .set_font(&gfx.gpu, &self.text, FontSpec::terminal(dpi)),
            None => Ok(()),
        };
        if let Err(err) = result {
            self.on_render_error(&err);
        }
        self.relayout(window, window.client_size_px());
        self.redraw()
    }

    pub(super) fn on_close(&mut self) -> Control {
        if self.closing {
            return Control::Idle;
        }
        self.closing = true;
        self.projects.stop();
        if let Some(metrics) = self.metrics.as_mut()
            && let Err(err) = metrics.finish()
        {
            warn!(kind = ?err.kind(), "metrics not written");
        }
        if self.tabs.panes().all(|pane| pane.session.is_none()) {
            // Nothing started yet: `main` waits for the starters and closes what they started.
            return Control::Exit;
        }
        info!(
            tabs = self.tabs.len(),
            "close requested; closing the sessions"
        );
        for pane in self.tabs.panes() {
            let _ = with_session(&self.shared, pane.session, Session::begin_close);
        }
        let shared = Arc::clone(&self.shared);
        let waker = self.waker.clone();
        let closer = thread::Builder::new()
            .name("dolf-close".into())
            .spawn(move || {
                let manager = lock(&shared.sessions).take();
                if let Some(mut manager) = manager {
                    manager.close_all();
                }
                shared.closed.store(true, Ordering::SeqCst);
                waker.wake();
            });
        match closer {
            Ok(handle) => {
                self.shared.keep(handle);
                Control::Idle
            }
            // `main` closes the sessions itself.
            Err(_) => Control::Exit,
        }
    }

    /// Handles one window event.
    fn dispatch(&mut self, window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::Key(key) => self.on_key(window, &key),
            WindowEvent::Text(ch) => self.on_text(ch),
            WindowEvent::Resized {
                width_px,
                height_px,
            } => self.on_resize(window, (width_px, height_px)),
            WindowEvent::Minimized => {
                // Nothing is drawn and the grid is kept until the window is restored.
                self.minimized = true;
                Control::Idle
            }
            WindowEvent::SecondDisplay => {
                self.on_second_display();
                Control::Idle
            }
            WindowEvent::MoveEnded { crossed } => {
                self.other_drivers.move_ended(crossed);
                Control::Idle
            }
            WindowEvent::DpiChanged { dpi } => self.on_dpi(window, dpi),
            WindowEvent::Focus(focused) => self.on_focus(window, focused),
            WindowEvent::CloseRequested => self.on_close(),
            WindowEvent::Wake => self.on_wake(window),
            WindowEvent::Marker(mark) => {
                // Without `--metrics-dir` the message is ignored (security rule S3).
                if let Some(metrics) = self.metrics.as_mut() {
                    metrics.on_marker(mark, dolf_platform::metrics::qpc_ticks());
                }
                Control::Idle
            }
            WindowEvent::TestCommand(code) => self.on_test_command(window, code),
            WindowEvent::MouseDown { .. }
            | WindowEvent::MouseUp { .. }
            | WindowEvent::MouseMove { .. }
            | WindowEvent::Wheel { .. } => self.on_pointer(window, &event),
            // Capture or focus lost with buttons held (also when a paste dialog opens from a
            // press): forget the press, whose release the window drops, and release the buttons
            // the application saw pressed.
            WindowEvent::MouseCancel => {
                // A separator drag ends where it is, and its cursor goes.
                self.end_separator_drag(window);
                self.cancel_field_press();
                self.chrome.on_cancel();
                // A view's pressed button is drawn: it goes back to normal on the next frame.
                let view_pressed = self.tabs.active_mut().is_some_and(|tab| {
                    let usage = tab
                        .usage_mut()
                        .is_some_and(|usage| usage.view.pressed.take().is_some());
                    let view = tab
                        .new_session_mut()
                        .is_some_and(|view| view.pressed.take().is_some());
                    usage || view
                });
                let releases = match self.tabs.focused_pane_mut() {
                    Some(tab) => tab.pointer.cancel(),
                    None => Vec::new(),
                };
                let control = self.apply_pointer(window, releases);
                if view_pressed {
                    merge(control, self.redraw())
                } else {
                    control
                }
            }
            WindowEvent::KeyUp(key) => self.on_key_up(&key),
            WindowEvent::ImeComposition { text, cursor } => self.on_ime_composition(text, cursor),
            WindowEvent::ImeCommit(text) => self.on_ime_commit(&text),
            WindowEvent::ImeEnd => self.end_composition(),
            WindowEvent::MouseLeave => {
                self.tooltip_leave(false);
                self.leave_bar();
                let changed = self.chrome.on_leave().redraw;
                let view = self.view_pointer_left();
                self.chrome_changed(changed || view)
            }
            WindowEvent::CaptionHover(button) => {
                self.tooltip_caption(button);
                let changed = self.chrome.on_caption_hover(button);
                self.chrome_changed(changed)
            }
            WindowEvent::CaptionPressed(button) => {
                let changed = self.chrome.on_caption_pressed(button);
                self.chrome_changed(changed)
            }
            WindowEvent::Maximized(maximized) => {
                let changed = self.chrome.on_maximized(maximized);
                self.chrome_changed(changed)
            }
            WindowEvent::AccessStarted => self.on_access_started(window),
            WindowEvent::Access(request) => self.on_access(window, &request),
        }
    }
}
