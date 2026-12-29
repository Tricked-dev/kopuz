//! Shared catalog and command adapter. Keep raw provider objects and tokens in the daemon.
use super::*;
use api::AssistantRow;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn field(item: &Value, key: &str) -> String {
    item[key]
        .as_str()
        .map(str::to_owned)
        .or_else(|| item[key].as_u64().map(|n| n.to_string()))
        .unwrap_or_default()
}

fn rows(response: &Value) -> Vec<AssistantRow> {
    let mut list = Vec::new();
    for group in [
        None,
        Some("tracks"),
        Some("albums"),
        Some("artists"),
        Some("playlists"),
        Some("radio"),
        Some("radios"),
    ] {
        let data = group.map_or(response, |key| &response[key]);
        let Some(items) = data.as_array() else {
            continue;
        };
        for item in items {
            let queue = item.get("queue_id").is_some() && item.get("queue_item_id").is_none();
            let media = item
                .get("media_item")
                .filter(|v| v.is_object())
                .unwrap_or(item);
            let reference = if queue {
                field(item, "queue_id")
            } else {
                field(media, "uri")
            };
            if reference.is_empty() || item["available"] == false {
                continue;
            }
            let kind = if queue {
                "queue".to_owned()
            } else {
                field(media, "media_type")
            };
            let artist = field(&media["artists"][0], "name");
            let detail = if queue {
                field(item, "state")
            } else if artist.is_empty() {
                kind.clone()
            } else {
                format!("{artist} • {kind}")
            };
            let title = field(media, "name");
            list.push(AssistantRow {
                title: if title.is_empty() {
                    reference.clone()
                } else {
                    title
                },
                detail,
                reference,
                kind,
                favorite: media["favorite"] == true,
                library_id: if media["provider"] == "library" {
                    field(media, "item_id")
                } else {
                    String::new()
                },
            });
        }
    }
    list
}

fn cache_dir(bytes: &[u8]) -> PathBuf {
    db::config_dir()
        .join("ma-cache")
        .join(URL_SAFE_NO_PAD.encode(Sha256::digest(bytes)))
}

pub(crate) async fn query(words: Vec<String>) -> Result<Vec<AssistantRow>> {
    if words.len() > 5 || words.iter().any(|w| w.len() > 4096) {
        return Err(ApiError::invalid_input("Invalid Music Assistant request"));
    }
    tokio::time::timeout(Duration::from_secs(15), async {
        let bytes = tokio::fs::read(db::config_dir().join("music-assistant.json"))
            .await
            .map_err(|_| ApiError::invalid_input("Configure Music Assistant first"))?;
        let cfg: Config = serde_json::from_slice(&bytes).map_err(|_| failed())?;
        let args: Vec<_> = words.iter().map(String::as_str).collect();
        let (method, data) = super::console::command(&args)?;
        let dir = cache_dir(&bytes);
        let path = dir.join(format!(
            "{}.json",
            URL_SAFE_NO_PAD.encode(Sha256::digest(data.to_string() + &method))
        ));
        let cached = method.ends_with("/library_items");
        if cached
            && let Ok(meta) = tokio::fs::metadata(&path).await
            && let Ok(time) = meta.modified()
            && time
                .elapsed()
                .is_ok_and(|age| age < Duration::from_secs(300))
            && let Ok(bytes) = tokio::fs::read(&path).await
            && let Ok(value) = serde_json::from_slice(&bytes)
        {
            return Ok(rows(&value));
        }
        let mut ws = login(&cfg.url, &cfg.token).await?;
        let result = call(&mut ws, &method, data).await?;
        if cached && tokio::fs::create_dir_all(&dir).await.is_ok() {
            if let Ok(mut file) = tempfile::NamedTempFile::new_in(&dir)
                && serde_json::to_writer(&mut file, &result).is_ok()
            {
                let _ = file.persist(path);
            }
        } else if method.starts_with("music/favorites/") || method.starts_with("music/playlists/") {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        Ok(rows(&result))
    })
    .await
    .map_err(|_| failed())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_maps_media_and_skips_unavailable() {
        let result = rows(
            &json!({"tracks":[{"name":"Sample","uri":"library://track/8","item_id":8,"provider":"library","artists":[{"name":"A"}],"media_type":"track","favorite":true},{"uri":"x","available":false}]}),
        );
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].library_id, "8");
        assert!(result[0].favorite);
        assert_eq!(result[0].detail, "A • track");
    }
}

/// Only keep an event connection while a frontend has a catalog open.
#[derive(Default)]
pub(crate) struct Updates {
    state: tokio::sync::Mutex<Option<(PathBuf, tokio::sync::watch::Sender<(u64, String)>)>>,
}

impl Updates {
    pub async fn changes(&self, revision: &str) -> Result<Vec<AssistantRow>> {
        let bytes = tokio::fs::read(db::config_dir().join("music-assistant.json"))
            .await
            .map_err(|_| failed())?;
        let cfg: Config = serde_json::from_slice(&bytes).map_err(|_| failed())?;
        let dir = cache_dir(&bytes);
        let mut state = self.state.lock().await;
        if state.as_ref().is_none_or(|(key, _)| key != &dir) {
            *state = Some((
                dir.clone(),
                tokio::sync::watch::channel((0, String::new())).0,
            ));
        }
        let tx = &state.as_ref().ok_or_else(failed)?.1;
        let start = tx.receiver_count() == 0 && tx.sender_count() == 1;
        let mut rx = tx.subscribe();
        if start {
            tokio::spawn(observe(cfg, dir, tx.clone()));
        }
        drop(state);
        let prev = revision.parse::<u64>().unwrap_or(0);
        if rx.borrow_and_update().0 == prev {
            let _ = tokio::time::timeout(Duration::from_secs(60), rx.changed()).await;
        }
        let (seq, kind) = rx.borrow().clone();
        Ok(vec![AssistantRow {
            reference: seq.to_string(),
            kind,
            ..Default::default()
        }])
    }
}

async fn observe(cfg: Config, dir: PathBuf, tx: tokio::sync::watch::Sender<(u64, String)>) {
    let mut delay = 1;
    loop {
        let connected =
            tokio::time::timeout(Duration::from_secs(12), login(&cfg.url, &cfg.token)).await;
        if let Ok(Ok(mut ws)) = connected {
            delay = 1;
            loop {
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_secs(20))=>{
                        if tx.receiver_count()==0{return}
                    }
                    message=read(&mut ws)=>{
                        let Ok(message)=message else {break};
                        if tx.receiver_count()==0{return}
                        let event=message["event"].as_str().unwrap_or_default();
                        let kind=match event{
                            "queue_updated"|"queue_items_updated"|"queue_added"|"queue_removed"|"player_added"|"player_removed"=>"queue",
                            "media_item_added"|"media_item_updated"|"media_item_deleted"|"library_updated"=>{
                                let _=tokio::fs::remove_dir_all(&dir).await;
                                "library"
                            },
                            _=>continue
                        };
                        tx.send_modify(|value|{value.0=value.0.wrapping_add(1);value.1=kind.to_owned();});
                    }
                }
            }
        }
        if tx.receiver_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(60);
    }
}
