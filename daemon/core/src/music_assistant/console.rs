//! NixOS control surface. Never accept arbitrary authenticated API methods.
use super::*;

const HELP:&str="kopuzd ma players | queues | search QUERY | library tracks|albums|artists|playlists|radios [OFFSET]
kopuzd ma queue QUEUE | play QUEUE [URI] | append QUEUE URI
kopuzd ma pause|next|previous|stop QUEUE | seek QUEUE SECONDS
kopuzd ma shuffle QUEUE on|off | repeat QUEUE off|one|all | volume PLAYER 0..100
kopuzd ma favorite URI | unfavorite TYPE LIBRARY_ID | playlist-add PLAYLIST_ID URI
kopuzd ma watch";

pub(super) fn command(words: &[&str]) -> Result<(String, Value)> {
    let bad = || ApiError::invalid_input(HELP);
    let num = |n: &str| n.parse::<u32>().map_err(|_| bad());
    let (method, args) = match words {
        ["players"] => ("players/all", json!({})),
        ["queues"] => ("player_queues/all", json!({})),
        ["search", q @ ..] if !q.is_empty() => (
            "music/search",
            json!({"search_query":q.join(" "),"limit":50}),
        ),
        [
            "library",
            kind @ ("tracks" | "albums" | "artists" | "playlists" | "radios"),
            rest @ ..,
        ] if rest.len() <= 1 => {
            let offset = rest.first().map_or(Ok(0), |n| num(n))?;
            return Ok((
                format!("music/{kind}/library_items"),
                json!({"limit":100,"offset":offset}),
            ));
        }
        ["queue", q] => (
            "player_queues/items",
            json!({"queue_id":q,"limit":100,"offset":0}),
        ),
        [op @ ("play" | "pause" | "previous" | "next" | "stop"), q] => {
            return Ok((format!("player_queues/{op}"), json!({"queue_id":q})));
        }
        [op @ ("play" | "append"), q, uri] => (
            "player_queues/play_media",
            json!({"queue_id":q,"media":uri,"option":if *op=="play" {"replace"}else{"add"}}),
        ),
        ["seek", q, n] => (
            "player_queues/seek",
            json!({"queue_id":q,"position":num(n)?}),
        ),
        ["volume", p, n] if num(n)? <= 100 => (
            "players/cmd/volume_set",
            json!({"player_id":p,"volume_level":num(n)?}),
        ),
        ["repeat", q, mode @ ("off" | "one" | "all")] => (
            "player_queues/repeat",
            json!({"queue_id":q,"repeat_mode":mode}),
        ),
        ["shuffle", q, mode @ ("on" | "off")] => (
            "player_queues/shuffle",
            json!({"queue_id":q,"shuffle_enabled":*mode=="on"}),
        ),
        ["favorite", uri] => ("music/favorites/add_item", json!({"item":uri})),
        ["unfavorite", kind, id] => (
            "music/favorites/remove_item",
            json!({"media_type":kind,"library_item_id":num(id)?}),
        ),
        ["playlist-add", id, uri] => (
            "music/playlists/add_playlist_tracks",
            json!({"db_playlist_id":num(id)?,"uris":[uri]}),
        ),
        _ => return Err(bad()),
    };
    Ok((method.into(), args))
}

#[cfg(target_os = "linux")]
pub async fn run(words: Vec<String>) -> Result<()> {
    use std::io::Write;
    let args: Vec<_> = words.iter().map(String::as_str).collect();
    let mut stdout = std::io::stdout();
    if matches!(args.as_slice(), [] | ["--help"] | ["help"]) {
        return writeln!(stdout, "{HELP}").map_err(|_| failed());
    }
    let watch = args == ["watch"];
    let result = tokio::time::timeout(Duration::from_secs(30), async {
        let cfg: Config = serde_json::from_slice(
            &tokio::fs::read(db::config_dir().join("music-assistant.json"))
                .await
                .map_err(|_| ApiError::invalid_input("Configure music-assistant.json first"))?,
        )
        .map_err(|_| failed())?;
        let mut ws = login(&cfg.url, &cfg.token).await?;
        if !watch {
            let (method, data) = command(&args)?;
            let response = call(&mut ws, &method, data).await?;
            writeln!(stdout, "{response}").map_err(|_| failed())?;
        }
        Ok::<_, ApiError>(ws)
    })
    .await
    .map_err(|_| failed())?;
    let mut ws = result?;
    while watch {
        let event = read(&mut ws).await?;
        if event["event"]
            .as_str()
            .is_some_and(|s| s.starts_with("player") || s.starts_with("queue"))
            && writeln!(stdout, "{event}").is_err()
        {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_arguments_and_limits() {
        assert_eq!(
            command(&["library", "tracks", "1500"]).unwrap().1["offset"],
            1500
        );
        assert!(command(&["volume", "pc", "101"]).is_err());
        assert_eq!(
            command(&["append", "pc", "library://track/1"]).unwrap().1["option"],
            "add"
        );
        assert!(command(&["auth"]).is_err());
    }
}
