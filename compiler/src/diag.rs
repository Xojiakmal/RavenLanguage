//! Xato xabarlari: kod, o'zbekcha matn va manbadagi joy.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    /// Dasturdagi fayl tartib raqami, 0 asosiy fayl.
    pub file: u32,
    pub line: u32,
    pub col: u32,
    pub len: u32,
}

impl Span {
    /// Fayl va qator bitta songa: runtime xabarlari va `#line` shundan foydalanadi.
    pub fn loc(&self) -> u32 {
        self.file << LINE_BITS | self.line.min(MAX_LINE)
    }

    pub fn from_loc(loc: u32) -> Span {
        Span { file: loc >> LINE_BITS, line: loc & MAX_LINE, col: 1, len: 1 }
    }
}

/// `raven_rt.h`dagi `rv_die` ham shu bo'linishni biladi.
pub const LINE_BITS: u32 = 20;
const MAX_LINE: u32 = (1 << LINE_BITS) - 1;
pub const MAX_FILES: usize = 1 << (31 - LINE_BITS);

#[derive(Clone, Debug)]
pub struct Diag {
    pub code: &'static str,
    pub msg: String,
    pub span: Span,
}

pub fn err(code: &'static str, span: Span, msg: impl Into<String>) -> Diag {
    Diag { code, msg: msg.into(), span }
}

impl Diag {
    pub fn render(&self, file: &str, src: &str) -> String {
        let Span { line, col, len, .. } = self.span;
        let text = src.lines().nth(line.saturating_sub(1) as usize).unwrap_or("");
        let num = line.to_string();
        let pad = " ".repeat(num.len());
        // Tab'lar saqlanadi, shunda ^ belgisi to'g'ri joyda turadi.
        let lead: String =
            text.chars().take(col.saturating_sub(1) as usize).map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
        let room = text.chars().count().saturating_sub(col.saturating_sub(1) as usize).max(1);
        let marks = "^".repeat((len.max(1) as usize).min(room));
        format!(
            "xato[{}]: {}\n{pad}--> {file}:{line}:{col}\n{pad} |\n{num} | {text}\n{pad} | {lead}{marks}\n",
            self.code, self.msg
        )
    }
}
