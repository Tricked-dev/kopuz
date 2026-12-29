//! Opt-in Music Assistant receiver for a trusted LAN.
use std::{path::Path, sync::Arc, time::Duration};

mod remote;
use crate::session::SessionHandle;
use sendspin::{
    ProtocolClientBuilder,
    audio::{
        AudioBuffer, CommitRejected, PlayerEvent, SyncedPlayer, SyncedPlayerConfig,
        decode::{Decoder, StreamDecoder},
    },
    protocol::messages::{AudioFormatSpec, PlayerState, PlayerStateCommand, PlayerV1Support},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;

#[derive(serde::Deserialize)]
struct Settings {
    server: String,
    name: String,
}

fn identity(dir: &Path) -> Result<String, Failure> {
    let path = dir.join("sendspin.id");
    match std::fs::read_to_string(&path) {
        Ok(value) => Ok(uuid::Uuid::parse_str(value.trim())?.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let id = uuid::Uuid::new_v4().to_string();
            std::fs::write(path, &id)?;
            Ok(id)
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn run(local: SessionHandle) {
    let dir = db::config_dir();
    let path = dir.join("sendspin.json");
    if !path.exists() {
        return;
    }
    let settings = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Settings>(&b).ok());
    let Some(settings) = settings else {
        tracing::warn!("invalid sendspin.json");
        return;
    };
    let Ok(id) = identity(&dir) else {
        tracing::warn!("unable to load Sendspin player identity");
        return;
    };
    let mut delay = 1;
    loop {
        let start = tokio::time::Instant::now();
        if let Err(error) = receive(&settings, &id, &local).await {
            tracing::warn!(%error, "Sendspin disconnected");
        }
        if start.elapsed().as_secs() > 60 {
            delay = 1;
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(60);
    }
}

async fn discover() -> Result<String, Failure> {
    use mdns_sd::{ServiceDaemon, ServiceEvent};
    let daemon = ServiceDaemon::new()?;
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        let events = daemon.browse("_sendspin-server._tcp.local.")?;
        while let Ok(event) = events.recv_async().await {
            if let ServiceEvent::ServiceResolved(service) = event
                && let Some(ip) = service.get_addresses_v4().into_iter().next()
                && let Some(path) = service.get_property_val_str("path")
                && path.starts_with('/')
            {
                return Ok::<_, Failure>(format!("ws://{ip}:{}{path}", service.port));
            }
        }
        Err("Sendspin discovery stopped".into())
    })
    .await;
    let _ = daemon.shutdown();
    result?
}

async fn receive(settings: &Settings, id: &str, local: &SessionHandle) -> Result<(), Failure> {
    let server = if settings.server == "auto" {
        discover().await?
    } else {
        settings.server.clone()
    };
    let client = ProtocolClientBuilder::builder()
        .client_id(id.to_owned())
        .metadata()
        .controller()
        .name(settings.name.clone())
        .player_v1_support(PlayerV1Support {
            supported_formats: ["flac", "opus", "pcm"]
                .into_iter()
                .map(|codec| AudioFormatSpec {
                    codec: codec.into(),
                    channels: 2,
                    sample_rate: 48_000,
                    bit_depth: 16,
                })
                .collect(),
            buffer_capacity: 4 * 1024 * 1024,
            supported_commands: vec!["volume".into(), "mute".into()],
        })
        .initial_player_state(PlayerState {
            volume: Some(50),
            muted: Some(false),
            static_delay_ms: Some(0),
            required_lead_time_ms: Some(500),
            min_buffer_ms: Some(500),
            supported_commands: Some(vec![PlayerStateCommand::SetStaticDelay]),
        })
        .build();
    let conn = tokio::time::timeout(Duration::from_secs(15), client.connect(server.as_str()))
        .await??
        .split();
    drop((conn.artwork, conn.visualizer));
    let mut messages = conn.messages;
    let mut report = remote::initial(&settings.name);
    let mut attachment = None;
    let controller = conn.controller.map(|controller| {
        Arc::new(remote::Remote {
            controller,
            route: rand::random(),
        })
    });
    let mut player = conn.player.attach_empty();
    let mut decoder: Option<StreamDecoder> = None;
    let mut output = None;
    tracing::info!("connected to Sendspin");
    loop {
        let event = tokio::select! {
            message=messages.recv()=>{
                let Some(message)=message else{break};
                if let sendspin::protocol::messages::Message::ServerState(state)=message
                    && let Some(metadata)=state.metadata {
                    remote::update(&mut report,metadata);
                    if attachment.is_some(){local.report_external(report.clone());}
                }
                continue;
            }
            event=player.recv()=>match event {Some(e)=>e,None=>break}
        };
        match event {
            PlayerEvent::Start(config) => {
                let next = StreamDecoder::new(&config)?;
                if output.is_none() {
                    let sink = SyncedPlayer::new(
                        next.format().clone(),
                        Arc::clone(&conn.clock_sync),
                        SyncedPlayerConfig::new(),
                    )?;
                    if let Some(remote) = controller.as_ref() {
                        if attachment.is_none() {
                            local.attach_external(remote.clone());
                            attachment = Some(remote::Attachment(local, remote.clone()));
                        }
                        report.route = Some(remote.route);
                        report.playing = true;
                        local.report_external(report.clone());
                    } else {
                        local.player_command(api::PlayerCommand::Pause).await?;
                    }
                    player.begin_output_install()?.install(sink.control())?;
                    output = Some(sink);
                }
                decoder = Some(next);
            }
            PlayerEvent::Audio(work) => {
                let Some(codec) = decoder.as_ref() else {
                    continue;
                };
                let buffer = AudioBuffer {
                    timestamp: work.timestamp(),
                    samples: codec.decode(work.data())?,
                    format: codec.format().clone(),
                };
                if let Err(CommitRejected::Output(err)) = work.commit(buffer) {
                    tracing::warn!(%err, "Sendspin buffer rejected");
                }
            }
            PlayerEvent::Clear => {}
            PlayerEvent::End => {
                report.playing = false;
                if attachment.is_some() {
                    local.report_external(report.clone());
                }
                player.release_output()?;
                output = None;
                decoder = None;
            }
            PlayerEvent::OutputLost(error) => return Err(error.into()),
        }
    }
    player.shutdown().await;
    drop(conn.guard);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn stable_per_installation() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let id = super::identity(a.path()).unwrap();
        assert_eq!(super::identity(a.path()).unwrap(), id);
        assert_ne!(super::identity(b.path()).unwrap(), id);
    }
}
