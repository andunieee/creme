//! What the wallet keeps of how it looks.

use super::{
    Engine,
    store::{Setting, SettingKey},
};

const REDUCE_MOTION_KEY: &str = "reduce_motion";

impl Engine {
    /// Whether the screens keep still instead of animating.
    pub fn reduce_motion(&self) -> bool {
        self.0
            .db
            .settings()
            .get(SettingKey(REDUCE_MOTION_KEY.to_owned()))
            .ok()
            .flatten()
            .and_then(|setting| serde_json::from_slice(&setting.data).ok())
            .unwrap_or(false)
    }

    pub fn set_reduce_motion(&self, reduce: bool) -> Result<(), String> {
        let data = serde_json::to_vec(&reduce).map_err(|e| e.to_string())?;
        self.0
            .db
            .settings()
            .upsert(&Setting {
                key: SettingKey(REDUCE_MOTION_KEY.to_owned()),
                data,
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
