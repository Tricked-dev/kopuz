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

Enable the Sendspin provider in Music Assistant. Use only a trusted LAN with a server accepting direct unpaired players. Do not expose port 8927 publicly. The endpoint is separate from the authenticated Music Assistant API. Restart the daemon after configuration changes. Each installation keeps its own sendspin.id. Select the player in Music Assistant to start playback. Control playback there. The receiver uses its own CPAL output and pauses local playback at stream start. Local DSP, now-playing metadata, Android background service control and automatic handover are not integrated yet.

## Signing

Run `scripts/personal-signing` once from a trusted machine with keytool, OpenSSL and GitHub CLI access to manage Actions secrets on the fork. Back up the generated key and password securely outside Git. Never change keys between updates. To retry after provisioning, rerun failed jobs on the branch build.
