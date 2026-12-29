use crate::external::{ExternalPlayer, ExternalReport};
use crate::session::SessionHandle;
use api::{ApiError, LoopMode};
use reader::{Track, TrackId};
use sendspin::protocol::{
    Controller,
    messages::{MetadataState, RepeatMode},
};
use std::sync::Arc;

pub(super) struct Remote {
    pub controller: Controller,
    pub route: u64,
}

fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::internal(e.to_string())
}

#[async_trait::async_trait]
impl ExternalPlayer for Remote {
    fn kind(&self) -> &'static str {
        "sendspin"
    }
    fn service(&self) -> config::MusicService {
        config::MusicService::Plugin
    }
    fn handles_service(&self, _: config::MusicService) -> bool {
        false
    }
    fn accepts_report(&self, route: Option<u64>) -> bool {
        route == Some(self.route)
    }
    fn has_remote_queue(&self) -> bool {
        true
    }
    fn remote_modes(&self) -> bool {
        true
    }
    async fn load(&self, _: &Track, _: Option<String>) -> Result<(), ApiError> {
        Err(ApiError::unsupported("Select media in Music Assistant"))
    }
    async fn pause(&self) -> Result<(), ApiError> {
        self.controller.pause().await.map_err(failed)
    }
    async fn resume(&self) -> Result<(), ApiError> {
        self.controller.play().await.map_err(failed)
    }
    async fn stop(&self) -> Result<(), ApiError> {
        self.controller.stop().await.map_err(failed)
    }
    async fn next(&self) -> Result<(), ApiError> {
        self.controller.next().await.map_err(failed)
    }
    async fn previous(&self) -> Result<(), ApiError> {
        self.controller.previous().await.map_err(failed)
    }
    async fn seek(&self, ms: u64) -> Result<(), ApiError> {
        self.controller.seek(ms).await.map_err(failed)
    }
    async fn set_volume(&self, volume: f32) -> Result<(), ApiError> {
        self.controller
            .set_volume((volume.clamp(0., 1.) * 100.).round() as u8)
            .await
            .map_err(failed)
    }
    async fn set_mode(
        &self,
        shuffle: Option<bool>,
        mode: Option<LoopMode>,
    ) -> Result<(), ApiError> {
        if let Some(value) = shuffle {
            self.controller.shuffle(value).await.map_err(failed)?;
        }
        if let Some(value) = mode {
            self.controller
                .repeat(match value {
                    LoopMode::None => RepeatMode::Off,
                    LoopMode::Queue => RepeatMode::All,
                    LoopMode::Track => RepeatMode::One,
                })
                .await
                .map_err(failed)?;
        }
        Ok(())
    }
}

pub(super) struct Attachment<'a>(pub &'a SessionHandle, pub Arc<Remote>);

impl Drop for Attachment<'_> {
    fn drop(&mut self) {
        self.0.detach_external_if(self.1.clone());
    }
}

pub(super) fn initial(name: &str) -> ExternalReport {
    ExternalReport {
        device: Some(name.into()),
        ..Default::default()
    }
}

pub(super) fn update(report: &mut ExternalReport, metadata: MetadataState) {
    let title = metadata.title.unwrap_or_else(|| {
        report
            .track
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_default()
    });
    if title.is_empty() {
        return;
    }
    let changed = report.track.as_ref().is_none_or(|t| t.title != title);
    if changed {
        report.position_ms = 0;
        report.cover_url = None;
        report.track = Some(Track {
            id: TrackId::Server {
                service: config::MusicService::Plugin,
                item_id: format!("sendspin:{}", uuid::Uuid::new_v4()),
            },
            title,
            artist: String::new(),
            album: String::new(),
            album_id: String::new(),
            duration: 0,
            khz: 48,
            cover: None,
            bitrate: 0,
            bit_depth: 16,
            bpm: None,
            track_number: None,
            disc_number: None,
            musicbrainz_release_id: None,
            musicbrainz_recording_id: None,
            musicbrainz_track_id: None,
            playlist_item_id: None,
            artists: Vec::new(),
            credits: Vec::new(),
            replay_gain: Default::default(),
            explicit: false,
            plays: None,
            counterpart: None,
        });
    }
    let Some(track) = report.track.as_mut() else {
        return;
    };
    if let Some(artist) = metadata.artist {
        track.artist = artist;
    }
    if let Some(album) = metadata.album {
        track.album = album;
    }
    if let Some(url) = metadata.artwork_url {
        report.cover_url =
            Some(url).filter(|u| u.starts_with("https://") || u.starts_with("http://"));
        track.cover = report.cover_url.clone();
    }
    if let Some(progress) = metadata.progress {
        track.duration = (progress.track_duration.max(0) as u64).div_ceil(1000);
        report.position_ms = progress.track_progress.max(0) as u64;
        report.playing = progress.playback_speed > 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_keeps_track_and_artwork() {
        let mut report = initial("Kopuz");
        update(
            &mut report,
            serde_json::from_value(serde_json::json!({
                "timestamp":1,"title":"Test","artist":"Example","album":"Album",
                "artwork_url":"https://example.invalid/cover"
            }))
            .unwrap(),
        );
        let id = report.track.as_ref().unwrap().id.clone();
        update(&mut report,serde_json::from_value(serde_json::json!({
            "timestamp":2,"progress":{"track_progress":4000,"track_duration":90000,"playback_speed":1000}
        })).unwrap());
        let track = report.track.unwrap();
        assert_eq!(track.id, id);
        assert_eq!(track.duration, 90);
        assert_eq!(track.artist, "Example");
        assert_eq!(report.position_ms, 4000);
        assert!(report.playing);
        assert_eq!(
            report.cover_url.as_deref(),
            Some("https://example.invalid/cover")
        );
    }
}
