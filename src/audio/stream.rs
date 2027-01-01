use super::PcmFormat;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamId(u32);

impl StreamId {
    pub const fn new(value: u32) -> Option<Self> {
        if value == 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamState {
    Stopped,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioStream {
    pub id: StreamId,
    pub format: PcmFormat,
    pub state: StreamState,
    pub volume: u8,
    pub priority: u8,
    pub muted: bool,
}

impl AudioStream {
    pub fn new(id: StreamId, format: PcmFormat, volume: u8, priority: u8) -> Self {
        Self {
            id,
            format,
            state: StreamState::Stopped,
            volume: volume.min(100),
            priority,
            muted: false,
        }
    }
}
