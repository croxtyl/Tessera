# Changed copies of other people's code

`webrtc-sys` is version 0.4.2 of LiveKit's bindings to WebRTC (Apache-2.0,
<https://github.com/livekit/rust-sdks>), without its tests and the scripts that build WebRTC.
Tessera adds two functions to it, which the published version has no way for:

- `set_track_volume` plays someone louder or quieter than they were sent.
- `set_voice_options` switches echo cancellation, noise suppression and automatic gain.

They are marked with "Tessera" in `src/audio_track.cpp`, `src/audio_track.rs`,
`src/peer_connection_factory.cpp` and `include/livekit/audio_track.h`.
