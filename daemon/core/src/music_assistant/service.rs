//! A remote catalog can coexist with a local source. Playback always uses the
//! selected Music Assistant queue, never a local scan or a media URI download.
use super::*;
use api::{FieldKind, FieldSpec, SourceDraft, Text};

pub(crate) const ID: &str = "music-assistant";

fn path() -> std::path::PathBuf {
    db::config_dir().join("music-assistant.json")
}

pub(crate) fn descriptor() -> api::ServiceInfo {
    let saved = std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice::<Config>(&b).ok());
    api::ServiceInfo {
        id: ID.into(),
        name: Text::literal("Music Assistant"),
        summary: Text::literal(
            "Stream your server’s library, search providers and play on any Music Assistant player",
        ),
        fields: vec![
            FieldSpec {
                key: "url".into(),
                label: Text::literal("Server WebSocket URL"),
                help: Some(Text::literal(
                    "Use wss://host/ws or ws://host:8095/ws. Plain ws sends credentials unencrypted.",
                )),
                kind: FieldKind::Text,
                required: true,
                value: saved.map(|s| s.url),
                ..Default::default()
            },
            FieldSpec {
                key: "token".into(),
                label: Text::literal("Long-lived access token"),
                help: Some(Text::literal(
                    "Connects one server. Reconnecting replaces the saved connection. Open Music Assistant to choose a playback queue.",
                )),
                kind: FieldKind::Secret,
                required: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn credentials(draft: &SourceDraft) -> Result<(String, &str)> {
    let url = api::value_of(&draft.values, "url")
        .unwrap_or_default()
        .trim();
    let token = api::value_of(&draft.secrets, "token")
        .unwrap_or_default()
        .trim();
    let invalid = || {
        ApiError::invalid_input(
            "Enter a Music Assistant WebSocket URL ending in /ws and an access token",
        )
    };
    let parsed = reqwest::Url::parse(url).map_err(|_| invalid())?;
    if !matches!(parsed.scheme(), "ws" | "wss")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !parsed.path().ends_with("/ws")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || token.is_empty()
    {
        return Err(invalid());
    }
    Ok((parsed.into(), token))
}

pub(crate) fn check(draft: &SourceDraft) -> Result<api::DraftCheck> {
    credentials(draft)?;
    Ok(api::DraftCheck {
        sign_in: api::SignInKind::None,
        problems: vec![],
    })
}

pub(crate) async fn save(draft: SourceDraft) -> Result<api::SourceInfo> {
    let (url, token) = credentials(&draft)?;
    tokio::time::timeout(Duration::from_secs(12), login(&url, token))
        .await
        .map_err(|_| failed())??;
    let file = path();
    let mut data = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v["url"] == url)
        .unwrap_or_else(|| json!({}));
    data["url"] = json!(url);
    data["token"] = json!(token);
    let name = if draft.name.trim().is_empty() {
        "Music Assistant".to_owned()
    } else {
        draft.name
    };
    data["name"] = json!(name);
    std::fs::create_dir_all(db::config_dir()).map_err(|_| failed())?;
    let temp = tempfile::NamedTempFile::new_in(db::config_dir()).map_err(|_| failed())?;
    serde_json::to_writer(temp.as_file(), &data).map_err(|_| failed())?;
    temp.persist(&file).map_err(|_| failed())?;
    Ok(api::SourceInfo {
        id: ID.into(),
        name,
        service: api::ServiceRef {
            id: ID.into(),
            name: Text::literal("Music Assistant"),
            ..Default::default()
        },
        authenticated: true,
        detail: Some(url),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accept_separate_credentials() {
        let mut d = SourceDraft::default();
        d.secrets.push(api::FieldValue {
            key: "token".into(),
            value: "private".into(),
        });
        for url in [
            "https://example/ws",
            "ws://user@example/ws",
            "ws://example/ws?token=x",
            "ws://example/",
        ] {
            d.values = vec![api::FieldValue {
                key: "url".into(),
                value: url.into(),
            }];
            assert!(check(&d).is_err());
        }
        d.values[0].value = "ws://example:8095/ws".into();
        assert!(check(&d).is_ok());
        d.secrets.clear();
        assert!(check(&d).is_err());
    }
}
