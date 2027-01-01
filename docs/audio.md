# NepOS Audio Architecture

## Implemented

- PCM formats: signed 8-, 16-, 24-, and 32-bit format metadata and 16-bit conversion helpers.
- Mono/stereo format descriptors for 44.1 kHz and 48 kHz.
- Bounded in-memory audio buffers with underrun/overrun detection.
- Mixer streams with play/pause/resume/stop, stream and master volume, mute, stereo balance, priority metadata, and clipping protection.
- Output/input device capability and selection interfaces.
- Audio manager playback, recording authorization, device enumeration, and bounded mono-16 resampling.
- Recording access is governed by the `CaptureAudio` account capability.
- PCM gain/balance effects and neutral effect settings.
- WAV RIFF/WAVE fmt/data header parsing for PCM 8/16/24/32-bit samples.
- System sound event/configuration types.

## Limitations

- No Intel HDA, AC'97, USB Audio Class, PCI audio, or QEMU virtual audio register driver is implemented.
- No codec decoder is implemented for OGG, FLAC, MP3, or AAC.
- WAV parsing does not synthesize audio playback or require a connected output device.
- Audio mixing is host/testable and fixed-capacity; no interrupt/DMA/deferred audio service is active.
- The desktop taskbar does not yet expose live controls backed by `AudioManager`.
- Recording can be authorized and state-tracked but has no physical capture driver.
- Hardware sample clocks, underrun callbacks, and concurrent kernel-interrupt processing require real drivers and a timer.
