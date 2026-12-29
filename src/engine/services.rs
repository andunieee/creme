//! The COP servers the wallet opened flows with, as services on the home screen: what each
//! called itself, its icon, and whether it is pinned there.

use std::{cmp::Reverse, collections::HashSet, time::Duration};

use base64::Engine as _;

use super::{
    Engine,
    store::{CopServer, CopServerUri},
};

/// The largest icon the wallet keeps.
const MAX_ICON: usize = 512 * 1024;

/// A server whose URI can start any number of flows.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceView {
    /// The `cop://` URI its flows are opened with.
    pub uri: String,
    /// The latest flow with it, to reopen.
    pub session: String,
    pub name: Option<String>,
    pub icon: Option<Vec<u8>>,
    pub pinned: bool,
}

impl Engine {
    /// The services, the latest opened first.
    pub fn services(&self) -> Result<Vec<ServiceView>, String> {
        let db = &self.0.db;
        let mut sessions = db.cop_sessions().all().map_err(|e| e.to_string())?;
        sessions.sort_by_key(|s| Reverse(s.last_opened));
        let mut seen = HashSet::new();
        let mut services = Vec::new();
        for session in sessions {
            if !seen.insert(session.uri.clone()) || self.is_gateway_management(&session.uri) {
                continue;
            }
            let server = db
                .cop_servers()
                .get(CopServerUri(session.uri.clone()))
                .map_err(|e| e.to_string())?;
            if server.as_ref().is_some_and(|s| s.single_use) {
                continue;
            }
            let (name, icon, pinned) = match server {
                Some(s) => (s.name.or(session.name), s.icon, s.pinned),
                None => (session.name, None, false),
            };
            services.push(ServiceView {
                uri: session.uri,
                session: session.id.0,
                name,
                icon,
                pinned,
            });
        }
        Ok(services)
    }

    /// Pin the service at `uri` to the home screen, or unpin it.
    pub fn pin_service(&self, uri: &str, pinned: bool) -> Result<(), String> {
        let mut server = self.server(uri)?;
        server.pinned = pinned;
        self.0
            .db
            .cop_servers()
            .upsert(&server)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Forget the service at `uri`: its sessions and what it said of itself. Payments made in
    /// them stay, without their session.
    pub fn delete_service(&self, uri: &str) -> Result<(), String> {
        let db = &self.0.db;
        let sessions = db.cop_sessions().all().map_err(|e| e.to_string())?;
        db.write(|tx| {
            for session in sessions.into_iter().filter(|s| s.uri == uri) {
                tx.cop_sessions().delete(session.id)?;
            }
            tx.cop_servers().delete(CopServerUri(uri.to_owned()))?;
            Ok::<_, orangedb::Error>(())
        })
        .map_err(|e| e.to_string())
    }

    /// Keep what the server at `uri` said of itself, fetching its icon if it is new.
    pub async fn note_server(
        &self,
        uri: String,
        name: Option<String>,
        icon_url: Option<String>,
        single_use: bool,
    ) -> Result<(), String> {
        let mut server = self.server(&uri)?;
        if server.icon_url != icon_url || (icon_url.is_some() && server.icon.is_none()) {
            server.icon = match icon_url.clone() {
                Some(url) => self.run(fetch_icon(url)).await.ok(),
                None => None,
            };
        }
        server.name = name;
        server.icon_url = icon_url;
        server.single_use = single_use;
        self.0
            .db
            .cop_servers()
            .upsert(&server)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn server(&self, uri: &str) -> Result<CopServer, String> {
        let stored = self
            .0
            .db
            .cop_servers()
            .get(CopServerUri(uri.to_owned()))
            .map_err(|e| e.to_string())?;
        Ok(stored.unwrap_or_else(|| CopServer {
            uri: CopServerUri(uri.to_owned()),
            name: None,
            icon_url: None,
            icon: None,
            single_use: false,
            pinned: false,
        }))
    }
}

/// The image at `url`: a `data:` URL, or one fetched over HTTP.
async fn fetch_icon(url: String) -> Result<Vec<u8>, String> {
    let bytes = match url.strip_prefix("data:") {
        Some(data) => decode_data(data)?,
        None => {
            let response = reqwest::Client::new()
                .get(&url)
                .timeout(Duration::from_secs(15))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
            if response
                .content_length()
                .is_some_and(|l| l as usize > MAX_ICON)
            {
                return Err("the icon is too large".into());
            }
            response.bytes().await.map_err(|e| e.to_string())?.to_vec()
        }
    };
    if bytes.is_empty() || bytes.len() > MAX_ICON {
        return Err("the icon is empty or too large".into());
    }
    Ok(bytes)
}

/// What a `data:` URL holds, given what follows `data:`.
pub(super) fn decode_data(data: &str) -> Result<Vec<u8>, String> {
    let (header, body) = data.split_once(',').ok_or("not a data URL")?;
    if header.ends_with(";base64") {
        return base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .map_err(|e| e.to_string());
    }
    let mut out = Vec::with_capacity(body.len());
    let mut bytes = body.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next(), bytes.next()];
            let hex = hex.map(|h| h.and_then(|h| (h as char).to_digit(16)));
            match hex {
                [Some(hi), Some(lo)] => out.push((hi * 16 + lo) as u8),
                _ => return Err("bad escape in data URL".into()),
            }
        } else {
            out.push(b);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::decode_data;

    #[test]
    fn decodes_data_urls() {
        assert_eq!(decode_data("image/png;base64,aGk=").unwrap(), b"hi");
        assert_eq!(decode_data("image/svg+xml,%3Csvg%3E").unwrap(), b"<svg>");
        assert_eq!(decode_data(",x").unwrap(), b"x");
    }
}
