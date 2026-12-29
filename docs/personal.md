# Personal Music Assistant builds

Use the personal/music-assistant branch of Tricked-dev/kopuz. Pushes build a NixOS closure and a separate ARM64 Android app. Each successful platform can publish independently. Only the signing job reads the personal signing secrets. Never install the intermediate APK.

## NixOS

Run the flake with `nix run 'github:Tricked-dev/kopuz/personal/music-assistant#kopuz'`. To pin a system installation, use that flake as an input and add `inputs.kopuz.packages.${pkgs.system}.kopuz` to `environment.systemPackages`.

For a trusted prebuilt x86_64 release, download its tar and checksum file to an empty directory. Verify the origin first. The archive is an unsigned binary cache, so only import a release you trust.

```sh
grep ' kopuz-nixos-x86_64.tar$' SHA256SUMS | sha256sum -c -
tar xf kopuz-nixos-x86_64.tar
sudo nix copy --no-check-sigs --from "file://$PWD/closure" "$(cat store-path)"
"$(cat store-path)/bin/kopuz"
```

Set up the receiver with Home Manager or write the equivalent JSON to `~/.config/kopuz/sendspin.json`.

```nix
xdg.configFile."kopuz/sendspin.json".text = builtins.toJSON {
  server = "ws://music-assistant.local:8927/sendspin";
  name = "Kopuz – alphard";
};
```

## Android

Open Settings → Playback → Music Assistant. Enter the direct Sendspin address and a unique display name. Save and restart the app. Clear the address and restart to disable it.

## Receiver

Enable the Sendspin provider in Music Assistant. Use only a trusted LAN with a server accepting direct unpaired players. Do not expose port 8927 publicly. The endpoint is separate from the authenticated Music Assistant API. Restart the daemon after configuration changes. Each installation keeps its own sendspin.id. Select the player in Music Assistant to start playback. Control playback there. The receiver uses its own CPAL output and pauses local playback at stream start. With controller and metadata roles enabled, playback uses Kopuz’s external session, including system media controls. Sendspin uses a separate output, so local EQ settings do not apply.

## Signing

The certificate is pinned to Android build 5. Restore its private archive using age with the matching GitHub RSA private key. Keep the archive and all decrypted files outside the checkout.

```sh
umask 077
dir="${XDG_DATA_HOME:-$HOME/.local/share}/kopuz-personal-signing"
mkdir -p "$dir"
age -d -i ~/.ssh/id_rsa kopuz-signing-backup.tar.age | tar -xf - -C "$dir"
```

Run `scripts/personal-signing` on a trusted machine with keytool and GitHub CLI access to manage Actions secrets on the fork. It refuses to upload a different certificate. Never change keys between updates. To retry after provisioning, rerun failed jobs on the branch build.

## Queue handover

Android has a separate Queue transfer form under Settings → Playback. On NixOS create `~/.config/kopuz/music-assistant.json` with mode 0600 and your own Music Assistant access token. Keep this file out of Git and the world-readable Nix store. Prefer a trusted TLS endpoint. A plain ws:// URL exposes your token to anyone able to intercept the connection.

```json
{
  "url": "wss://music.example.org/ws",
  "token": "REPLACE_WITH_YOUR_PERSONAL_TOKEN",
  "local_queue": "YOUR_KOPUZ_PLAYER_ID",
  "take_over_from": "YOUR_PHONE_PLAYER_ID",
  "return_on_exit": false
}
```

Only url and token are needed for manual transfers. Start playback through Music Assistant, open Kopuz's output picker and choose the Move entry naming both devices. The daemon requests a fresh snapshot each time the picker opens and verifies eligibility again before sending a transfer. The server swaps queues, so an idle destination's previous queue can move to the source. Paused and unavailable destinations are excluded.

The optional local_queue and take_over_from values are Music Assistant queue IDs, not display names. Supply both for one automatic attempt five seconds after daemon startup. Set return_on_exit to true to attempt the reverse on graceful daemon shutdown. Process kills, offline starts and a receiver still registering when the check runs can prevent handover. This does not transfer a local Kopuz queue.

## NixOS control commands

Use `auto` as the Sendspin server value to discover the first IPv4 Sendspin server on a trusted local network. If multiple servers advertise, specify the exact address instead. Discovery is for audio only and never receives the API token.

The flake includes `kopuzd ma`. This client reads the same private music-assistant.json. It prints JSON for scripts and works without the desktop open. Replace QUEUE, PLAYER and URI with actual values returned by your server. Library pages contain up to 100 items. Play with a URI replaces the selected queue, while append keeps existing entries.

```sh
kopuzd ma players
kopuzd ma queues
kopuzd ma search 'live acoustic'
kopuzd ma library tracks 100
kopuzd ma library playlists
kopuzd ma queue QUEUE
kopuzd ma append QUEUE URI
kopuzd ma play QUEUE
kopuzd ma volume PLAYER 35
kopuzd ma watch
```

Run `kopuzd ma help` for the other controls. Watch streams player and queue events until interrupted. Other commands open a connection per invocation.


## Native library

On desktop open the output picker and expand Music Assistant. On Android open Settings → Playback → Open Music Assistant library. Choose a queue, then browse or search. Play replaces the destination queue. Append keeps existing entries. Favorites require library write access. Open catalog views subscribe to Music Assistant changes. Library pages are cached for up to five minutes per connection and invalidated by media change events.
