use std::fmt;
use std::sync::Arc;

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    NoClient,
    Connecting,
    WaitingForApproval,
    Ready,
    Error(String),
}

#[derive(Clone)]
pub struct Avatar(pub Arc<image::RgbaImage>);

impl PartialEq for Avatar {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

impl fmt::Debug for Avatar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Avatar{:?}", self.0.dimensions())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub avatar_hash: Option<String>,
    pub avatar: Option<Avatar>,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    pub volume: f32,
    pub local_mute: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub people: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notification {
    pub seq: u64,
    pub title: String,
    pub body: String,
    pub icon_url: Option<String>,
    pub icon: Option<Avatar>,
}

pub const MAX_NOTIFICATIONS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscordState {
    pub status: Status,
    pub user: Option<String>,
    pub user_id: Option<String>,
    pub channel: Option<Channel>,
    pub last_channel: Option<Channel>,
    pub favourites: Vec<Channel>,
    pub members: Vec<Member>,
    pub self_mute: bool,
    pub self_deaf: bool,
    pub ping: Option<u32>,
    pub notifications: Vec<Notification>,
    pub notified: u64,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

pub fn member(vs: &Value) -> Option<Member> {
    let user = vs.get("user")?;
    let st = vs.get("voice_state").unwrap_or(&Value::Null);
    Some(Member {
        id: s(user, "id")?,
        name: s(vs, "nick")
            .or_else(|| s(user, "global_name"))
            .or_else(|| s(user, "username"))
            .unwrap_or_else(|| "?".into()),
        avatar_hash: s(user, "avatar"),
        avatar: None,
        speaking: false,
        muted: b(st, "self_mute") || b(st, "mute"),
        deafened: b(st, "self_deaf") || b(st, "deaf"),
        volume: vs.get("volume").and_then(Value::as_f64).unwrap_or(100.0) as f32,
        local_mute: b(vs, "mute"),
    })
}

pub fn channel(data: &Value) -> Channel {
    Channel {
        id: s(data, "id").unwrap_or_default(),
        name: s(data, "name").unwrap_or_else(|| "voice".into()),
        people: data.get("voice_states").and_then(Value::as_array).map_or(0, Vec::len),
    }
}

impl DiscordState {
    pub fn apply_user_settings(&mut self, data: &Value) -> bool {
        let id = data.get("user_id").and_then(Value::as_str).unwrap_or_default();
        let Some(m) = self.members.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        if let Some(v) = data.get("volume").and_then(Value::as_f64) {
            m.volume = v as f32;
        }
        if let Some(mute) = data.get("mute").and_then(Value::as_bool) {
            m.local_mute = mute;
        }
        true
    }

    pub fn set_channel(&mut self, data: &Value) {
        let new = (!data.is_null()).then(|| channel(data));
        if let Some(old) = self.channel.take()
            && new.as_ref().is_none_or(|n| n.id != old.id)
        {
            self.last_channel = Some(old);
        }
        let Some(new) = new else {
            self.members.clear();
            return;
        };
        self.channel = Some(new);
        let keep: Vec<Member> = std::mem::take(&mut self.members);
        self.members = data
            .get("voice_states")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(member)
            .map(|mut m| {
                if let Some(old) = keep.iter().find(|o| o.id == m.id && o.avatar_hash == m.avatar_hash) {
                    m.avatar = old.avatar.clone();
                }
                m
            })
            .collect();
    }

    pub fn apply_event(&mut self, evt: &str, data: &Value) -> bool {
        match evt {
            "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => {
                let Some(mut m) = member(data) else { return false };
                match self.members.iter_mut().find(|o| o.id == m.id) {
                    Some(old) => {
                        m.speaking = old.speaking;
                        if old.avatar_hash == m.avatar_hash {
                            m.avatar = old.avatar.clone();
                        }
                        *old = m;
                    }
                    None => self.members.push(m),
                }
                true
            }
            "VOICE_STATE_DELETE" => {
                let id = data.pointer("/user/id").and_then(Value::as_str).unwrap_or_default();
                let before = self.members.len();
                self.members.retain(|m| m.id != id);
                before != self.members.len()
            }
            "SPEAKING_START" | "SPEAKING_STOP" => {
                let id = data.get("user_id").and_then(Value::as_str).unwrap_or_default();
                let on = evt == "SPEAKING_START";
                match self.members.iter_mut().find(|m| m.id == id) {
                    Some(m) if m.speaking != on => {
                        m.speaking = on;
                        true
                    }
                    _ => false,
                }
            }
            "VOICE_SETTINGS_UPDATE" => {
                self.self_mute = b(data, "mute");
                self.self_deaf = b(data, "deaf");
                true
            }
            "VOICE_CONNECTION_STATUS" => {
                let ping = data
                    .get("average_ping")
                    .or_else(|| data.get("last_ping"))
                    .and_then(Value::as_f64)
                    .map(|p| p.round() as u32);
                let changed = ping != self.ping;
                self.ping = ping;
                changed
            }
            "NOTIFICATION_CREATE" => {
                self.notified += 1;
                self.notifications.push(Notification {
                    seq: self.notified,
                    title: s(data, "title").unwrap_or_else(|| "discord".into()),
                    body: s(data, "body").unwrap_or_default(),
                    icon_url: s(data, "icon_url"),
                    icon: None,
                });
                let extra = self.notifications.len().saturating_sub(MAX_NOTIFICATIONS);
                self.notifications.drain(..extra);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn channel() -> Value {
        json!({
            "id": "100", "name": "hangout",
            "voice_states": [
                { "nick": "Fox", "user": { "id": "1", "username": "fox_user", "avatar": "abc" },
                  "voice_state": { "self_mute": false, "self_deaf": false } },
                { "user": { "id": "2", "username": "owl", "global_name": "Owl" },
                  "voice_state": { "self_mute": true, "self_deaf": true } },
                { "user": {} }
            ]
        })
    }

    #[test]
    fn parses_a_channel() {
        let mut st = DiscordState::default();
        st.set_channel(&channel());
        assert_eq!(st.channel.as_ref().unwrap().name, "hangout");
        assert_eq!(st.members.len(), 2);
        assert_eq!(st.members[0].name, "Fox");
        assert_eq!(st.members[0].avatar_hash.as_deref(), Some("abc"));
        assert_eq!(st.members[1].name, "Owl");
        assert!(st.members[1].muted && st.members[1].deafened);
        assert_eq!(st.members[0].volume, 100.0);
        assert_eq!(st.channel.as_ref().unwrap().people, 3);
        st.set_channel(&Value::Null);
        assert!(st.channel.is_none() && st.members.is_empty());
        assert_eq!(st.last_channel.as_ref().unwrap().name, "hangout", "remembers where you were");
    }

    #[test]
    fn local_mute_and_server_mute_are_separate() {
        let m = member(&json!({
            "user": { "id": "1", "username": "a" }, "mute": true, "volume": 150.0,
            "voice_state": { "mute": false, "self_mute": false }
        }))
        .unwrap();
        assert!(m.local_mute && !m.muted);
        assert_eq!(m.volume, 150.0);
        let mut st = DiscordState { members: vec![m], ..Default::default() };
        assert!(st.apply_user_settings(&json!({ "user_id": "1", "volume": 80.0, "mute": false })));
        assert!(!st.members[0].local_mute && st.members[0].volume == 80.0);
        assert!(!st.apply_user_settings(&json!({ "user_id": "9", "volume": 1.0 })));
    }

    #[test]
    fn ping_and_notifications() {
        let mut st = DiscordState::default();
        assert!(st.apply_event("VOICE_CONNECTION_STATUS", &json!({ "state": "VOICE_CONNECTED", "average_ping": 23.6 })));
        assert_eq!(st.ping, Some(24));
        assert!(!st.apply_event("VOICE_CONNECTION_STATUS", &json!({ "average_ping": 24.1 })));
        for i in 0..7 {
            st.apply_event("NOTIFICATION_CREATE", &json!({ "title": format!("t{i}"), "body": "hi" }));
        }
        assert_eq!(st.notified, 7);
        assert_eq!(st.notifications.len(), MAX_NOTIFICATIONS);
        assert_eq!(st.notifications.last().unwrap().title, "t6");
    }

    #[test]
    fn applies_events() {
        let mut st = DiscordState::default();
        st.set_channel(&channel());
        assert!(st.apply_event("SPEAKING_START", &json!({ "user_id": "1" })));
        assert!(st.members[0].speaking);
        assert!(!st.apply_event("SPEAKING_START", &json!({ "user_id": "1" })), "no change, no redraw");
        assert!(st.apply_event(
            "VOICE_STATE_UPDATE",
            &json!({ "user": { "id": "1", "username": "fox_user", "avatar": "abc" }, "voice_state": { "self_mute": true } })
        ));
        assert!(st.members[0].muted && st.members[0].speaking, "update keeps speaking");
        assert!(st.apply_event("VOICE_STATE_CREATE", &json!({ "user": { "id": "3", "username": "cat" } })));
        assert_eq!(st.members.len(), 3);
        assert!(st.apply_event("VOICE_STATE_DELETE", &json!({ "user": { "id": "2" } })));
        assert_eq!(st.members.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["1", "3"]);
        assert!(st.apply_event("VOICE_SETTINGS_UPDATE", &json!({ "mute": true, "deaf": false })));
        assert!(st.self_mute && !st.self_deaf);
        assert!(!st.apply_event("SOMETHING_ELSE", &json!({})));
    }
}
