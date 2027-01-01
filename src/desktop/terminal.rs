use crate::desktop::input;
use crate::graphics::{
    color::Color,
    drawing::{self, Rect, TextAlign},
    font_manager::FontManager,
    surface::RasterTarget,
    text::draw_text,
    GraphicsError,
};
use crate::shell::{BashError, BashExecutor, BashInvocation, BashRuntime};

const INPUT_CAPACITY: usize = 96;
const HISTORY_CAPACITY: usize = 8;
const DISPLAY_CAPACITY: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CommandLine {
    bytes: [u8; INPUT_CAPACITY],
    length: usize,
}

impl CommandLine {
    const EMPTY: Self = Self {
        bytes: [0; INPUT_CAPACITY],
        length: 0,
    };

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.length]).unwrap_or("")
    }
}

pub struct TerminalSession {
    input: CommandLine,
    history: [Option<CommandLine>; HISTORY_CAPACITY],
    history_next: usize,
    history_count: usize,
    history_offset: Option<usize>,
    last_command: Option<CommandLine>,
    last_command_status: &'static str,
}

impl TerminalSession {
    pub const fn new() -> Self {
        Self {
            input: CommandLine::EMPTY,
            history: [None; HISTORY_CAPACITY],
            history_next: 0,
            history_count: 0,
            history_offset: None,
            last_command: None,
            last_command_status: "BASH RUNTIME UNAVAILABLE",
        }
    }

    pub fn handle_key(&mut self, code: u16) -> bool {
        match code {
            input::KEY_ENTER => self.submit(),
            input::KEY_BACKSPACE => self.backspace(),
            input::KEY_UP => self.recall_previous(),
            input::KEY_DOWN => self.recall_next(),
            0x20..=0x7e if self.input.length < INPUT_CAPACITY => {
                self.input.bytes[self.input.length] = code as u8;
                self.input.length += 1;
                self.history_offset = None;
            }
            _ => return false,
        }
        true
    }

    pub fn input(&self) -> &str {
        self.input.as_str()
    }

    pub fn history_count(&self) -> usize {
        self.history_count
    }

    pub fn last_command(&self) -> Option<&str> {
        self.last_command.as_ref().map(CommandLine::as_str)
    }

    pub fn last_command_status(&self) -> &'static str {
        self.last_command_status
    }

    pub fn render<T: RasterTarget>(
        &self,
        target: &mut T,
        font: &FontManager<'_>,
    ) -> Result<(), GraphicsError> {
        drawing::clear(target, Color::rgb(20, 27, 35))?;
        draw_text(
            target,
            font,
            "BASH TERMINAL",
            8,
            8,
            Color::rgb(136, 220, 237),
            TextAlign::Left,
        )?;
        drawing::fill_rect(
            target,
            Rect::new(8, 24, target.width().saturating_sub(16) as u32, 1),
            Color::rgb(64, 87, 100),
        )?;

        if let Some(command) = &self.last_command {
            draw_text(
                target,
                font,
                "LAST COMMAND",
                8,
                34,
                Color::rgb(190, 207, 216),
                TextAlign::Left,
            )?;
            draw_display_line(target, font, b"CMD ", command, 8, 46, Color::WHITE)?;
            draw_text(
                target,
                font,
                self.last_command_status,
                8,
                62,
                Color::rgb(255, 190, 115),
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                "NO PROCESS OR SYSCALL",
                8,
                78,
                Color::rgb(190, 207, 216),
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                "COMMAND NOT EXECUTED",
                8,
                94,
                Color::rgb(190, 207, 216),
                TextAlign::Left,
            )?;
        } else {
            draw_text(
                target,
                font,
                "BASH IS NOT INSTALLED",
                8,
                43,
                Color::rgb(255, 190, 115),
                TextAlign::Left,
            )?;
            draw_text(
                target,
                font,
                "KERNEL RUNTIME IS REQUIRED",
                8,
                59,
                Color::rgb(190, 207, 216),
                TextAlign::Left,
            )?;
        }

        drawing::fill_rect(
            target,
            Rect::new(
                8,
                target.height().saturating_sub(22) as i32,
                target.width().saturating_sub(16) as u32,
                1,
            ),
            Color::rgb(64, 87, 100),
        )?;
        draw_display_line(
            target,
            font,
            b"IN ",
            &self.input,
            8,
            target.height().saturating_sub(14) as i32,
            Color::WHITE,
        )
    }

    fn submit(&mut self) {
        if self.input.length == 0 {
            return;
        }
        let command = self.input;
        self.last_command = Some(command);
        self.history[self.history_next] = Some(command);
        self.history_next = (self.history_next + 1) % HISTORY_CAPACITY;
        self.history_count = (self.history_count + 1).min(HISTORY_CAPACITY);
        self.history_offset = None;

        let args = ["-c", command.as_str()];
        let invocation = BashInvocation {
            executable: crate::shell::BASH_EXECUTABLE,
            arguments: &args,
            environment: &[],
            working_directory: "/",
            stdin: b"",
        };
        let mut stdout = [0; 512];
        let mut stderr = [0; 512];
        let mut runtime = BashRuntime::new();
        self.last_command_status = match runtime.execute(invocation, &mut stdout, &mut stderr) {
            Ok(_) => "COMMAND COMPLETED",
            Err(BashError::RuntimeUnavailable) => "BASH RUNTIME UNAVAILABLE",
        };
        self.input = CommandLine::EMPTY;
    }

    fn backspace(&mut self) {
        self.input.length = self.input.length.saturating_sub(1);
        self.input.bytes[self.input.length] = 0;
        self.history_offset = None;
    }

    fn recall_previous(&mut self) {
        if self.history_count == 0 {
            return;
        }
        let offset = self
            .history_offset
            .unwrap_or(0)
            .saturating_add(1)
            .min(self.history_count);
        self.history_offset = Some(offset);
        self.load_history_offset(offset);
    }

    fn recall_next(&mut self) {
        let Some(offset) = self.history_offset else {
            return;
        };
        if offset <= 1 {
            self.history_offset = None;
            self.input = CommandLine::EMPTY;
        } else {
            self.history_offset = Some(offset - 1);
            self.load_history_offset(offset - 1);
        }
    }

    fn load_history_offset(&mut self, offset: usize) {
        let index = (self.history_next + HISTORY_CAPACITY - offset) % HISTORY_CAPACITY;
        self.input = self.history[index].unwrap_or(CommandLine::EMPTY);
    }
}

impl Default for TerminalSession {
    fn default() -> Self {
        Self::new()
    }
}

fn draw_display_line<T: RasterTarget>(
    target: &mut T,
    font: &FontManager<'_>,
    prefix: &[u8],
    line: &CommandLine,
    x: i32,
    y: i32,
    color: Color,
) -> Result<(), GraphicsError> {
    let mut display = [b' '; DISPLAY_CAPACITY];
    let prefix_len = prefix.len().min(DISPLAY_CAPACITY);
    display[..prefix_len].copy_from_slice(&prefix[..prefix_len]);
    let visible_len = line.length.min(DISPLAY_CAPACITY - prefix_len);
    let start = line.length - visible_len;
    for (destination, source) in display[prefix_len..prefix_len + visible_len]
        .iter_mut()
        .zip(&line.bytes[start..line.length])
    {
        *destination = if font.supports_character(*source as char) {
            *source
        } else {
            b'?'
        };
    }
    let text = core::str::from_utf8(&display[..prefix_len + visible_len]).unwrap_or("");
    draw_text(target, font, text, x, y, color, TextAlign::Left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{color::PixelFormat, surface::Surface};

    #[test]
    fn captures_commands_and_replays_bounded_history_without_fake_execution() {
        let mut terminal = TerminalSession::new();
        for character in "echo hello".bytes() {
            assert!(terminal.handle_key(character as u16));
        }
        assert!(terminal.handle_key(input::KEY_ENTER));

        assert_eq!(terminal.last_command(), Some("echo hello"));
        assert_eq!(terminal.history_count(), 1);
        assert_eq!(terminal.last_command_status(), "BASH RUNTIME UNAVAILABLE");
        assert!(terminal.handle_key(input::KEY_UP));
        assert_eq!(terminal.input(), "echo hello");
        assert!(terminal.handle_key(input::KEY_DOWN));
        assert_eq!(terminal.input(), "");
    }

    #[test]
    fn renders_runtime_error_and_rejects_unsupported_input_events() {
        let mut terminal = TerminalSession::new();
        assert!(!terminal.handle_key(input::KEY_LEFT));

        let format = PixelFormat::new(32, 8, 16, 8, 8, 8, 0).unwrap();
        let mut bytes = [0; 240 * 136 * 4];
        let mut surface = Surface::new(&mut bytes, 240, 136, 240 * 4, format).unwrap();
        terminal
            .render(
                &mut surface,
                &FontManager::new(crate::desktop::theme::ThemeKind::Aero),
            )
            .unwrap();
        terminal.handle_key(b'x' as u16);
        terminal.handle_key(input::KEY_ENTER);
        terminal
            .render(
                &mut surface,
                &FontManager::new(crate::desktop::theme::ThemeKind::Aero),
            )
            .unwrap();
        assert_eq!(terminal.last_command_status(), "BASH RUNTIME UNAVAILABLE");
    }
}
