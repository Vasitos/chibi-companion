//! Chibi Link: pair with a friend so each one sees the other's chibi.

use chibi_companion::calendar::validate_safe_https_url;
use chibi_companion::chibi_link::{
    derive_topic_and_key, generate_pairing_code, load_group_snapshot, publish_one_shot, room_topic,
    GroupSnapshot, LinkConfig, LinkConnection, DEFAULT_RELAY_URL, MAX_GROUP_PEERS,
};
use chibi_companion::i18n::{tr, trf};
use eframe::egui::{self, RichText, Ui};

use crate::studio::theme_bridge::{color, success};
use crate::studio::widgets::{badge, card, muted, primary, section, text_field, title};
use crate::studio::{Cx, Event};

/// Longest name the link sends to the other computer.
const MAX_NICKNAME: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Chat,
    Settings,
}

pub struct ChibiLink {
    draft: LinkConfig,
    chat_input: String,
    room_label_input: String,
    section: Section,
    sending: bool,
}

impl ChibiLink {
    pub fn new(saved: &LinkConfig) -> Self {
        Self {
            draft: saved.clone(),
            chat_input: String::new(),
            room_label_input: String::new(),
            section: if saved.enabled {
                Section::Chat
            } else {
                Section::Settings
            },
            sending: false,
        }
    }

    pub fn has_unsaved_changes(&self, saved: &LinkConfig) -> bool {
        !self.chat_input.is_empty() || !self.draft.same_connection(saved)
    }

    /// Follows changes made by the companion unless there are unsaved edits.
    pub fn sync(&mut self, before: &LinkConfig, after: &LinkConfig) {
        if self.draft.same_connection(before) {
            self.draft = after.clone();
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        let enabled = cx.settings.chibi_link.enabled;
        let snap = load_group_snapshot(&cx.settings.chibi_link);
        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                &p,
                "Chibi Link",
                tr("El chibi de tu amigo aparece en tu pantalla, y el tuyo en la suya"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Single prominent master toggle button to activate / deactivate Chibi Link!
                if enabled {
                    if ui.button(tr("Desactivar Chibi Link")).clicked() {
                        self.disconnect(cx);
                    }
                } else if primary(ui, &p, tr("Activar Chibi Link")).clicked() && self.save(cx, true) {
                    self.section = Section::Chat;
                }

            });
        });
        ui.add_space(6.0);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        ui.horizontal_wrapped(|ui| {
            if enabled && snap.connection == LinkConnection::Ready && !snap.peers.is_empty() {
                badge(
                    ui,
                    &trf("Conectado ({0} en línea)", &[&snap.peers.len()]),
                    success(&p),
                );
            } else if enabled && snap.connection == LinkConnection::Ready {
                badge(ui, tr("Activado · Buscando amigos…"), color(p.accent));
            } else if enabled {
                badge(ui, tr("Conectando con Chibi Link…"), color(p.accent));
            } else {
                badge(ui, tr("Desactivado"), color(p.text_muted));
            }
            if self.section == Section::Settings && cx.settings.chibi_link.share_private_preview {
                muted(ui, &p, tr("Chibis privados visibles en RAM (E2EE)"));
            }
        });
        ui.add_space(10.0);

        let previous_section = self.section;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.section, Section::Chat, tr("Chat y personas"));
            ui.selectable_value(&mut self.section, Section::Settings, tr("Ajustes"));
        });
        if previous_section == Section::Settings && self.section == Section::Chat {
            self.flush(cx);
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .id_salt(match self.section {
                Section::Chat => "link-chat",
                Section::Settings => "link-settings",
            })
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(940.0) - 8.0);
                match self.section {
                    Section::Chat if ui.available_width() >= 760.0 => {
                        ui.columns(2, |columns| {
                            card(&p).show(&mut columns[0], |ui| self.chat(ui, cx, &snap));
                            card(&p).show(&mut columns[1], |ui| self.people(ui, cx, &snap));
                        });
                    }
                    Section::Chat => {
                        card(&p).show(ui, |ui| self.chat(ui, cx, &snap));
                        ui.add_space(10.0);
                        card(&p).show(ui, |ui| self.people(ui, cx, &snap));
                    }
                    Section::Settings => {
                        card(&p).show(ui, |ui| self.connection(ui, cx));
                        ui.add_space(10.0);
                        card(&p).show(ui, |ui| self.saved_rooms(ui, cx));
                    }
                }
            });
    }

    fn saved_rooms(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Salas guardadas y favoritos"));
        muted(
            ui,
            &p,
            tr("Guarda tus salas frecuentes (por ejemplo Pareja o Amigos) para cambiar de sala en 1 clic. Solo te conectas a una sala a la vez."),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.room_label_input)
                    .hint_text(tr("Nombre de la sala (ej. Pareja, Amigos)"))
                    .desired_width(240.0),
            );
            let can_save = derive_topic_and_key(&self.draft.pairing_code).is_ok();
            if ui
                .add_enabled(can_save, egui::Button::new(tr("Guardar sala actual")))
                .clicked()
            {
                let label = self.room_label_input.trim().to_string();
                let mut temp = self.draft.clone();
                match temp.save_current_room(&label) {
                    Ok(()) => {
                        let new_rooms = temp.saved_rooms.clone();
                        if cx.update_settings(|s| s.chibi_link.saved_rooms = new_rooms) {
                            self.draft.saved_rooms = cx.settings.chibi_link.saved_rooms.clone();
                            self.room_label_input.clear();
                            cx.toast(tr("Sala guardada"));
                        }
                    }
                    Err(e) => cx.error(e),
                }
            }
        });

        let rooms = cx.settings.chibi_link.sorted_saved_rooms();
        if rooms.is_empty() {
            ui.add_space(4.0);
            muted(ui, &p, tr("Aún no tienes salas guardadas."));
            return;
        }
        let active_topic = derive_topic_and_key(&cx.settings.chibi_link.pairing_code)
            .map(|(t, _)| t)
            .ok();
        ui.add_space(6.0);
        for room in rooms {
            let is_active = cx.settings.chibi_link.enabled
                && active_topic.as_deref() == Some(room.id.as_str());
            ui.horizontal_wrapped(|ui| {
                let star = if room.favorite { "★" } else { "☆" };
                if ui
                    .button(star)
                    .on_hover_text(tr("Marcar o quitar favorito"))
                    .clicked()
                    && cx.update_settings(|s| s.chibi_link.toggle_favorite_room(&room.id))
                {
                    self.draft.saved_rooms = cx.settings.chibi_link.saved_rooms.clone();
                }
                ui.label(
                    RichText::new(&room.label)
                        .strong()
                        .color(if is_active {
                            color(p.accent)
                        } else {
                            color(p.text)
                        }),
                );
                if is_active {
                    badge(ui, tr("Activa"), success(&p));
                } else if ui.button(tr("Conectar")).clicked()
                    && cx.update_settings(|s| {
                        s.chibi_link.switch_to_room(&room.id);
                    })
                {
                    self.draft = cx.settings.chibi_link.clone();
                    cx.toast(trf("Conectado a «{0}»", &[&room.label]));
                }
                if ui.button(tr("Quitar")).clicked()
                    && cx.update_settings(|s| s.chibi_link.remove_saved_room(&room.id))
                {
                    self.draft.saved_rooms = cx.settings.chibi_link.saved_rooms.clone();
                    cx.toast(tr("Sala eliminada"));
                }
            });
        }
    }

    fn connection(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Conexión y emparejamiento"));
        ui.add_space(4.0);
        let nickname = text_field(ui, &p, tr("Tu apodo"), &mut self.draft.nickname);
        let code = text_field(
            ui,
            &p,
            tr("Código de emparejamiento (el mismo en los dos equipos)"),
            &mut self.draft.pairing_code,
        );
        let mut code_finished = code.lost_focus() || code.changed() && !code.has_focus();
        if !self.draft.pairing_code.is_empty() {
            if let Err(error) = derive_topic_and_key(&self.draft.pairing_code) {
                muted(ui, &p, error);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Generar código")).clicked() {
                self.draft.pairing_code = generate_pairing_code();
                code_finished = true;
            }
            let has_code = !self.draft.pairing_code.trim().is_empty();
            if ui
                .add_enabled(has_code, egui::Button::new(tr("Copiar")))
                .clicked()
            {
                ui.ctx()
                    .copy_text(self.draft.pairing_code.trim().to_string());
                cx.toast(tr("Código copiado"));
            }
            let saved = !cx.settings.chibi_link.pairing_code.is_empty();
            if ui
                .add_enabled(saved, egui::Button::new(tr("Olvidar conexión")))
                .on_hover_text(tr("Borra el código y el amigo recordado de este equipo"))
                .clicked()
                && cx.update_settings(|s| s.chibi_link.forget())
            {
                self.draft = cx.settings.chibi_link.clone();
                cx.toast(tr("Conexión olvidada"));
            }
        });
        muted(
            ui,
            &p,
            tr("Compártelo solo con tu amigo: cifra de extremo a extremo todo lo que se envían."),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(tr("Tamaño máximo del grupo (Chibi Group)"));
            let mut max_p = self.draft.effective_max_peers() as u8;
            if ui
                .add(egui::Slider::new(&mut max_p, 1..=(MAX_GROUP_PEERS as u8)))
                .changed()
            {
                self.draft.max_group_peers = max_p;
                cx.update_settings(|s| s.chibi_link.max_group_peers = max_p);
            }
        });
        let mut announce = self.draft.announce_peer_activity;
        if ui
            .checkbox(
                &mut announce,
                tr("Anunciar cuando un amigo escucha música, ve videos o juega"),
            )
            .changed()
        {
            self.draft.announce_peer_activity = announce;
            cx.update_settings(|s| s.chibi_link.announce_peer_activity = announce);
        }
        let mut games = self.draft.mini_games;
        if ui
            .checkbox(&mut games, tr("Los chibis juegan entre ellos de vez en cuando"))
            .changed()
        {
            self.draft.mini_games = games;
            cx.update_settings(|s| s.chibi_link.mini_games = games);
        }
        muted(ui, &p, tr("Piedra, papel o tijera, atrapadas, duelos de baile o pelota. Si los dos juegan, escuchan música o ven algo a la vez, sus chibis también. No interrumpen mientras estudias."));
        ui.add_space(4.0);
        let mut share_priv = self.draft.share_private_preview;
        if ui
            .checkbox(
                &mut share_priv,
                tr("Mostrar mi chibi privado a mis amigos (solo vista en RAM)"),
            )
            .changed()
        {
            self.draft.share_private_preview = share_priv;
            cx.update_settings(|s| s.chibi_link.share_private_preview = share_priv);
        }
        muted(
            ui,
            &p,
            tr("Si usas un personaje privado o no publicado, tus amigos podrán verlo en su pantalla cifrado E2EE y solo en memoria RAM: nunca se guarda en disco ni pueden quedárselo."),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            badge(
                ui,
                if self.draft.use_custom_relay {
                    tr("Relay personalizado")
                } else {
                    tr("Cloudflare Workers (Por defecto · E2EE)")
                },
                if self.draft.use_custom_relay {
                    color(p.accent)
                } else {
                    success(&p)
                },
            );
        });
        let mut relay_finished = false;
        ui.collapsing(tr("Opciones avanzadas"), |ui| {
            relay_finished = ui.checkbox(
                &mut self.draft.use_custom_relay,
                tr("Usar servidor de retransmisión personalizado (avanzado)"),
            ).changed();
            if self.draft.use_custom_relay {
                let relay = text_field(
                    ui,
                    &p,
                    tr("Servidor de retransmisión"),
                    &mut self.draft.relay_url,
                );
                relay_finished |= relay.lost_focus() || relay.changed() && !relay.has_focus();
                if !self.draft.relay_url.trim().is_empty() {
                    if let Err(error) = validate_safe_https_url(&self.draft.relay_url) {
                        muted(ui, &p, error);
                    }
                }
                muted(
                    ui,
                    &p,
                    trf(
                        "Debe ser el mismo en los dos equipos. Vacío usa {0}",
                        &[&DEFAULT_RELAY_URL],
                    ),
                );
            } else {
                muted(
                    ui,
                    &p,
                    tr("Todos los usuarios usan automáticamente el servidor oficial E2EE en Cloudflare Workers (gratis, sin registros ni límites por IP)."),
                );
            }
        });

        let nickname_finished = nickname.lost_focus() || nickname.changed() && !nickname.has_focus();
        self.save_valid_edits(cx, nickname_finished, code_finished, relay_finished);
    }

    pub fn flush(&mut self, cx: &mut Cx) {
        if self.config_changed(&cx.settings.chibi_link) {
            self.save_valid_edits(cx, true, true, true);
        }
    }

    fn save_valid_edits(&mut self, cx: &mut Cx, nickname: bool, code: bool, relay: bool) {
        if !nickname && !code && !relay {
            return;
        }
        let saved = &cx.settings.chibi_link;
        let mut next = saved.clone();
        if nickname {
            let value: String = self.draft.nickname.trim().chars().take(MAX_NICKNAME).collect();
            next.nickname = if value.is_empty() { LinkConfig::default().nickname } else { value };
        }
        let valid_code = code && derive_topic_and_key(&self.draft.pairing_code).is_ok();
        if valid_code {
            next.pairing_code = self.draft.pairing_code.trim().to_owned();
        }
        let mut valid_relay = false;
        if relay {
            let url = self.draft.relay_url.trim();
            let valid_url = if self.draft.use_custom_relay && !url.is_empty() {
                validate_safe_https_url(url)
            } else {
                Ok(DEFAULT_RELAY_URL.to_owned())
            };
            if let Ok(url) = valid_url {
                next.use_custom_relay = self.draft.use_custom_relay;
                next.relay_url = url;
                valid_relay = true;
            }
        }
        if !next.same_connection(saved) && !cx.update_settings(|s| apply_connection(&mut s.chibi_link, next)) {
            return;
        }
        let saved = &cx.settings.chibi_link;
        if nickname {
            self.draft.nickname.clone_from(&saved.nickname);
        }
        if valid_code {
            self.draft.pairing_code.clone_from(&saved.pairing_code);
        }
        if valid_relay {
            self.draft.relay_url.clone_from(&saved.relay_url);
        }
    }

    fn people(&self, ui: &mut Ui, cx: &Cx, snap: &GroupSnapshot) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Personas conectadas"));
        let link = cx.settings.chibi_link.clone();
        if !snap.peers.is_empty() {
            for peer in &snap.peers {
                ui.horizontal_wrapped(|ui| {
                    badge(ui, tr("En línea"), success(&p));
                    let name = display_sender(snap, &peer.name, &peer.sid);
                    ui.label(RichText::new(name).size(16.0).color(color(p.accent)));
                    if !peer.activity_label.is_empty() {
                        muted(ui, &p, format!("· {}", tr(&peer.activity_label)));
                    }
                });
            }
        } else if link.last_peer_name.is_empty() {
            muted(
                ui,
                &p,
                tr("Todavía no se ha conectado nadie con este código."),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                badge(ui, tr("Sin conexión"), color(p.text_muted));
                ui.label(RichText::new(&link.last_peer_name).color(color(p.accent)));
            });
            if !link.last_peer_char_id.is_empty() {
                muted(ui, &p, trf("Personaje: {0}", &[&link.last_peer_char_id]));
            }
            muted(
                ui,
                &p,
                tr("Se reconecta solo cuando los dos están en línea."),
            );
        }
    }

    fn chat(&mut self, ui: &mut Ui, cx: &mut Cx, snap: &GroupSnapshot) {
        let p = cx.palette();
        ui.set_width(ui.available_width());
        section(ui, tr("Mensajes recientes"));
        if snap.messages.is_empty() {
            muted(ui, &p, tr("Todavía no hay mensajes en esta sala."));
        } else {
            egui::ScrollArea::vertical()
                .id_salt("link-message-history")
                .stick_to_bottom(true)
                .max_height(260.0)
                .show(ui, |ui| {
                    for msg in &snap.messages {
                        let name = if msg.outgoing {
                            tr("Tú").to_owned()
                        } else {
                            display_sender(snap, &msg.from, &msg.sender_sid)
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("{name}:")).strong().color(color(p.accent)));
                            ui.label(&msg.text);
                        });
                    }
                });
        }

        if !cx.settings.chibi_link.enabled {
            if ui.button(tr("Abrir ajustes de Chibi Link")).clicked() {
                self.section = Section::Settings;
            }
            return;
        }

        ui.add_space(8.0);
        let can_send = snap.connection == LinkConnection::Ready && !snap.peers.is_empty();
        if !can_send {
            muted(ui, &p, tr("Podrás enviar mensajes cuando haya alguien conectado."));
        }
        let label = ui.label(tr("Enviar mensaje al grupo"));
        let input = ui
            .add(
                egui::TextEdit::singleline(&mut self.chat_input)
                    .char_limit(160)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal_wrapped(|ui| {
            let writable = can_send && !self.sending && !self.chat_input.trim().is_empty();
            let clicked = ui
                .add_enabled_ui(writable, |ui| primary(ui, &p, tr("Enviar")))
                .inner
                .clicked();
            if writable && (clicked || enter) {
                self.send(cx, "msg", self.chat_input.trim().to_owned());
                input.request_focus();
            }
            for (kind, title) in [
                ("wave", tr("👋 Saludar")),
                ("heart", tr("❤️ Corazón")),
                ("cheer", tr("✨ Ánimos")),
            ] {
                if ui.add_enabled(can_send && !self.sending, egui::Button::new(title)).clicked() {
                    self.send(cx, "react", kind.to_owned());
                }
            }
        });
        if self.sending {
            muted(ui, &p, tr("Enviando por Chibi Link…"));
        }
    }

    fn send(&mut self, cx: &Cx, kind: &'static str, text: String) {
        self.sending = true;
        let link = cx.settings.chibi_link.clone();
        let id = cx.settings.active_character.clone();
        let remote = cx.remote.clone();
        std::thread::spawn(move || {
            let result = publish_one_shot(&link, kind, &text, &id);
            remote.send(Event::LinkSent {
                room: room_topic(&link),
                message: (kind == "msg").then_some(text),
                result,
            });
        });
    }

    pub fn send_finished(
        &mut self,
        cx: &mut Cx,
        room: String,
        message: Option<String>,
        result: Result<(), String>,
    ) {
        self.sending = false;
        if !cx.settings.chibi_link.enabled || room != room_topic(&cx.settings.chibi_link) {
            return;
        }
        match result {
            Ok(()) => {
                if let Some(message) = message {
                    if self.chat_input.trim() == message {
                        self.chat_input.clear();
                    }
                    cx.toast(tr("Mensaje enviado"));
                } else {
                    cx.toast(tr("Reacción enviada"));
                }
            }
            Err(e) => cx.error(e),
        }
    }

    /// Leaves unsaved edits alone, so it works even with a half-typed code.
    fn disconnect(&mut self, cx: &mut Cx) {
        if cx.update_settings(|s| s.chibi_link.enabled = false) {
            self.draft.enabled = false;
            cx.toast(tr("Chibi Link en pausa; el código sigue guardado"));
        }
    }

    pub fn config_changed(&self, saved: &LinkConfig) -> bool {
        !self.draft.same_connection(saved)
    }

    pub fn discard_config(&mut self, saved: &LinkConfig) {
        self.draft = saved.clone();
    }

    pub fn save(&mut self, cx: &mut Cx, enabled: bool) -> bool {
        let new = match cleaned(&self.draft, enabled) {
            Ok(new) => new,
            Err(e) => {
                cx.error(e);
                return false;
            }
        };
        if cx.update_settings(|s| apply(&mut s.chibi_link, new)) {
            self.draft = cx.settings.chibi_link.clone();
            cx.toast(if enabled {
                tr("Chibi Link activado")
            } else {
                tr("Cambios guardados")
            });
            true
        } else {
            false
        }
    }
}

fn display_sender(snap: &GroupSnapshot, name: &str, sid: &str) -> String {
    let folded_name = name.to_lowercase();
    let duplicate = snap
        .peers
        .iter()
        .map(|peer| (peer.name.as_str(), peer.sid.as_str()))
        .chain(snap.messages.iter().map(|msg| (msg.from.as_str(), msg.sender_sid.as_str())))
        .any(|(other, other_sid)| {
            !other_sid.is_empty() && other_sid != sid && other.to_lowercase() == folded_name
        });
    if duplicate && !sid.is_empty() {
        let mut short: Vec<_> = sid.chars().rev().take(5).collect();
        short.reverse();
        let short: String = short.into_iter().collect();
        format!("{name} · {short}")
    } else {
        name.to_owned()
    }
}

fn cleaned(draft: &LinkConfig, enabled: bool) -> Result<LinkConfig, &'static str> {
    let mut new = LinkConfig {
        enabled,
        max_group_peers: draft.effective_max_peers() as u8,
        announce_peer_activity: draft.announce_peer_activity,
        mini_games: draft.mini_games,
        share_private_preview: draft.share_private_preview,
        use_custom_relay: draft.use_custom_relay,
        ..LinkConfig::default()
    };
    let nickname: String = draft.nickname.trim().chars().take(MAX_NICKNAME).collect();
    if !nickname.is_empty() {
        new.nickname = nickname;
    }
    new.pairing_code = draft.pairing_code.trim().to_string();
    if enabled || !new.pairing_code.is_empty() {
        derive_topic_and_key(&new.pairing_code)?;
    }
    if draft.use_custom_relay && !draft.relay_url.trim().is_empty() {
        new.relay_url = validate_safe_https_url(&draft.relay_url)?;
    } else {
        new.relay_url = DEFAULT_RELAY_URL.to_string();
    }
    Ok(new)
}

/// Keeps the remembered friend, which the companion may have just updated, unless the
/// code now belongs to someone else.
fn apply_connection(saved: &mut LinkConfig, mut new: LinkConfig) {
    new.max_group_peers = saved.max_group_peers;
    new.announce_peer_activity = saved.announce_peer_activity;
    new.mini_games = saved.mini_games;
    new.share_private_preview = saved.share_private_preview;
    apply(saved, new);
}

fn apply(saved: &mut LinkConfig, new: LinkConfig) {
    if saved.pairing_code != new.pairing_code {
        saved.forget_peer();
    }
    *saved = LinkConfig {
        last_peer_name: std::mem::take(&mut saved.last_peer_name),
        last_peer_char_id: std::mem::take(&mut saved.last_peer_char_id),
        saved_rooms: std::mem::take(&mut saved.saved_rooms),
        ..new
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protect_unsent_messages_and_connection_edits_on_minimize() {
        let saved = link("ABC");
        let mut view = ChibiLink::new(&saved);
        assert!(!view.has_unsaved_changes(&saved));
        view.chat_input.push('a');
        assert!(view.has_unsaved_changes(&saved));
        assert!(!view.config_changed(&saved));
        view.draft.nickname.push('x');
        view.discard_config(&saved);
        assert_eq!(view.chat_input, "a");
        assert!(!view.config_changed(&saved));
        view.chat_input.clear();
        view.draft.nickname.push('x');
        assert!(view.has_unsaved_changes(&saved));
    }

    fn link(code: &str) -> LinkConfig {
        LinkConfig {
            pairing_code: code.into(),
            last_peer_name: "Lenis".into(),
            last_peer_char_id: "rias".into(),
            ..Default::default()
        }
    }

    #[test]
    fn drafts_are_cleaned_and_validated() {
        let code = generate_pairing_code();
        let mut draft = link(&format!("  {code} "));
        draft.nickname = "  ".into();
        draft.relay_url = String::new();
        let new = cleaned(&draft, true).unwrap();
        assert_eq!((new.pairing_code, new.enabled), (code.clone(), true));
        assert_eq!(new.nickname, LinkConfig::default().nickname);
        assert_eq!(new.relay_url, DEFAULT_RELAY_URL);

        assert!(cleaned(&link(""), true).is_err());
        assert!(cleaned(&link(""), false).is_ok());
        assert!(cleaned(&link("corto"), false).is_err());
        draft.use_custom_relay = true;
        draft.relay_url = "http://example.com".into();
        assert!(cleaned(&draft, true).is_err());
    }

    #[test]
    fn a_new_code_forgets_the_previous_friend() {
        let (a, b) = (generate_pairing_code(), generate_pairing_code());
        let mut saved = link(&a);
        apply(&mut saved, cleaned(&link(&a), true).unwrap());
        assert!(saved.enabled && saved.last_peer_name == "Lenis");
        apply(&mut saved, cleaned(&link(&b), true).unwrap());
        assert_eq!(
            (saved.pairing_code.as_str(), saved.last_peer_name.as_str()),
            (&*b, "")
        );
        assert!(saved.last_peer_char_id.is_empty());
    }

    #[test]
    fn a_remembered_friend_does_not_count_as_an_edit() {
        let before = link("a");
        let mut after = before.clone();
        after.last_peer_name = "Otra".into();
        let mut view = ChibiLink::new(&before);
        view.sync(&before, &after);
        assert_eq!(view.draft, after);
        view.draft.nickname = "Yo".into();
        view.sync(&after, &before);
        assert_eq!(view.draft.nickname, "Yo");
    }
}
