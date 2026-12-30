//! Queue handover. The server owns position, playback and queue contents.
use api::{ApiError, ExternalDevice};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(serde::Deserialize)]
struct Config {
    url: String,
    token: String,
    take_over_from: Option<String>,
    local_queue: Option<String>,
    #[serde(default)]
    return_on_exit: bool,
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
type Result<T> = std::result::Result<T, ApiError>;

fn failed() -> ApiError {
    ApiError::internal("Music Assistant connection or command failed")
}

async fn read(ws: &mut Socket) -> Result<Value> {
    while let Some(frame) = ws.next().await {
        match frame.map_err(|_| failed())? {
            Message::Text(text) => return serde_json::from_str(&text).map_err(|_| failed()),
            Message::Close(_) => break,
            Message::Ping(_) => ws.flush().await.map_err(|_| failed())?,
            _ => {}
        }
    }
    Err(failed())
}

async fn call(ws: &mut Socket, command: &str, args: Value) -> Result<Value> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let msg = json!({"message_id":id, "command":command,"args":args});
    ws.send(Message::Text(msg.to_string().into()))
        .await
        .map_err(|_| failed())?;
    let mut parts = Vec::new();
    loop {
        let mut reply = read(ws).await?;
        if reply["message_id"] != id {
            continue;
        }
        if !reply["error_code"].is_null() {
            return Err(failed());
        }
        if reply["partial"] == true || !parts.is_empty() {
            parts.append(reply["result"].as_array_mut().ok_or_else(failed)?);
            if reply["partial"] != true {
                return Ok(Value::Array(parts));
            }
        } else {
            return Ok(reply["result"].take());
        }
    }
}

fn routes(queues: &[Value], players: &[Value]) -> Vec<ExternalDevice> {
    let mut result = Vec::new();
    let lookup = |q: &Value| {
        players
            .iter()
            .find(|p| p["player_id"] == q["queue_id"] && p["available"] == true)
    };
    for source in queues
        .iter()
        .filter(|q| q["active"] == true && q["state"] == "playing")
    {
        let Some(from) = lookup(source) else { continue };
        for dest in queues.iter().filter(|q| q["state"] == "idle") {
            let Some(to) = lookup(dest) else { continue };
            if to["playback_state"] != "idle" && to["state"] != "idle" {
                continue;
            }
            if !to["synced_to"].is_null() || !to["active_group"].is_null() {
                continue;
            }
            let (Some(a), Some(b)) = (from["player_id"].as_str(), to["player_id"].as_str()) else {
                continue;
            };
            if a == b {
                continue;
            }
            let label = |p: &Value| {
                p["display_name"]
                    .as_str()
                    .or(p["name"].as_str())
                    .or(p["player_id"].as_str())
                    .unwrap_or_default()
                    .to_owned()
            };
            result.push(ExternalDevice {
                id: format!("ma:{}", json!([a, b])),
                name: format!("Move {} → {}", label(from), label(to)),
                active: false,
                kind: "Music Assistant".into(),
                icon: api::schema::Icon::Class("fa-solid fa-volume-high".into()),
                output: None,
                picker: None,
            });
        }
    }
    result
}

pub enum Action<'a> {
    List,
    Move(&'a str, &'a (dyn Fn() -> bool + Sync)),
    Start,
    Exit,
}

pub async fn request(action: Action<'_>) -> Result<Vec<ExternalDevice>> {
    tokio::time::timeout(Duration::from_secs(8), execute(action))
        .await
        .map_err(|_| failed())?
}

async fn execute(action: Action<'_>) -> Result<Vec<ExternalDevice>> {
    let path = db::config_dir().join("music-assistant.json");
    if !path.exists() && !matches!(action, Action::Move(..)) {
        return Ok(vec![]);
    }
    let bytes = tokio::fs::read(path).await.map_err(|_| failed())?;
    let cfg: Config = serde_json::from_slice(&bytes).map_err(|_| failed())?;
    connected(action, cfg).await
}

async fn connected(action: Action<'_>, cfg: Config) -> Result<Vec<ExternalDevice>> {
    let target = match action {
        Action::List => None,
        Action::Move(id, _) => Some(id.to_owned()),
        Action::Start | Action::Exit => {
            let (Some(other), Some(local)) = (cfg.take_over_from, cfg.local_queue) else {
                return Ok(vec![]);
            };
            let pair = match action {
                Action::Start => [other, local],
                Action::Exit if cfg.return_on_exit => [local, other],
                _ => return Ok(vec![]),
            };
            Some(format!("ma:{}", json!(pair)))
        }
    };
    let mut ws = login(&cfg.url, &cfg.token).await?;
    let players = call(&mut ws, "players/all", json!({})).await?;
    let queues = call(&mut ws, "player_queues/all", json!({})).await?;
    let devices = routes(
        queues.as_array().ok_or_else(failed)?,
        players.as_array().ok_or_else(failed)?,
    );
    if let Some(id) = target {
        if !devices.iter().any(|d| d.id == id) {
            return Err(ApiError::invalid_input(
                "No playing source or available idle destination",
            ));
        }
        let [a, b]: [String; 2] = serde_json::from_str(&id[3..]).map_err(|_| failed())?;
        if let Action::Move(_, cancelled) = action
            && cancelled()
        {
            return Ok(vec![]);
        }
        call(
            &mut ws,
            "player_queues/transfer",
            json!({"source_queue_id":a,"target_queue_id":b,"auto_play":true}),
        )
        .await?;
    }
    let _ = ws.close(None).await;
    Ok(devices)
}

async fn login(url: &str, token: &str) -> Result<Socket> {
    crate::boot::ensure_crypto_provider();
    let (mut ws, _) = connect_async(url).await.map_err(|_| failed())?;
    let hello = read(&mut ws).await?;
    if hello["schema_version"].as_u64().unwrap_or_default() < 28 {
        return Err(failed());
    }
    let auth = call(&mut ws, "auth", json!({"token":token})).await?;
    if auth.is_null() || auth == false {
        return Err(failed());
    }
    Ok(ws)
}

mod console;
pub(crate) mod service;
pub(crate) mod library;
#[cfg(target_os = "linux")]
pub use console::run as music_assistant_command;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_playing_to_available_idle() {
        let queues = json!([{"queue_id":"phone","active":true,"state":"playing"},{"queue_id":"pc","state":"idle"}]);
        let mut players = json!([{"player_id":"phone","available":true},{"player_id":"pc","available":true,"playback_state":"idle"}]);
        let list = |p: &Value| routes(queues.as_array().unwrap(), p.as_array().unwrap());
        assert_eq!(list(&players)[0].id, r#"ma:["phone","pc"]"#);
        players[1]["available"] = json!(false);
        assert!(list(&players).is_empty());
        players[1]["available"] = json!(true);
        players[1]["playback_state"] = json!("playing");
        assert!(list(&players).is_empty());
    }

    #[tokio::test]
    async fn transfer_rechecks_live_state_and_handles_partial_replies() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            socket
                .send(Message::Text(
                    json!({"schema_version": 32}).to_string().into(),
                ))
                .await
                .unwrap();
            for cmd in [
                "auth",
                "players/all",
                "player_queues/all",
                "player_queues/transfer",
            ] {
                let frame = socket.next().await.unwrap().unwrap();
                let request: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(request["command"], cmd);
                let id = &request["message_id"];
                let result = match cmd {
                    "auth" => {
                        assert_eq!(request["args"]["token"], "test");
                        json!(true)
                    }
                    "players/all" => {
                        for msg in [
                            json!({"event":"player_updated"}),
                            json!({"message_id":id,"partial":true,"result":[{"player_id":"phone","available":true}]}),
                        ] {
                            socket
                                .send(Message::Text(msg.to_string().into()))
                                .await
                                .unwrap();
                        }
                        json!([{"player_id":"desktop","available":true,"playback_state":"idle"}])
                    }
                    "player_queues/all" => {
                        json!([{"queue_id":"phone","active":true,"state":"playing"},{"queue_id":"desktop","state":"idle"}])
                    }
                    _ => {
                        assert_eq!(
                            request["args"],
                            json!({"source_queue_id":"phone","target_queue_id":"desktop","auto_play":true})
                        );
                        Value::Null
                    }
                };
                socket
                    .send(Message::Text(
                        json!({"message_id":id,"result":result}).to_string().into(),
                    ))
                    .await
                    .unwrap();
            }
            let _ = socket.next().await;
        });
        let config = Config {
            url,
            token: "test".into(),
            local_queue: Some("desktop".into()),
            take_over_from: Some("phone".into()),
            return_on_exit: false,
        };
        tokio::time::timeout(Duration::from_secs(3), connected(Action::Start, config))
            .await
            .unwrap()
            .unwrap();
        server.await.unwrap();
    }
}
