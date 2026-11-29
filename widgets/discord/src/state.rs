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
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscordState {
    pub status: Status,
    pub user: Option<String>,
    pub channel: Option<Channel>,
    pub members: Vec<Member>,
    pub self_mute: bool,
    pub self_deaf: bool,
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
        muted: b(st, "self_mute") || b(st, "mute") || b(vs, "mute"),
        deafened: b(st, "self_deaf") || b(st, "deaf"),
    })
}

impl DiscordState {
    pub fn set_channel(&mut self, data: &Value) {
        if data.is_null() {
            self.channel = None;
            self.members.clear();
            return;
        }
        self.channel = Some(Channel {
            id: s(data, "id").unwrap_or_default(),
            name: s(data, "name").unwrap_or_else(|| "voice".into()),
        });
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
        st.set_channel(&Value::Null);
        assert!(st.channel.is_none() && st.members.is_empty());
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
