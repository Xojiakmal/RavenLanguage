//! Xato xabarlari: kod, o'zbekcha matn va manbadagi joy.

use crate::json::Json;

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
    /// Shu joydagi matn o'rniga yoziladigan to'g'ri variant.
    pub fix: Option<(Span, String)>,
}

pub fn err(code: &'static str, span: Span, msg: impl Into<String>) -> Diag {
    Diag { code, msg: msg.into(), span, fix: None }
}

impl Diag {
    pub fn json(&self, file: &str) -> Json {
        let at = |s: &Span| [("line", s.line), ("col", s.col), ("len", s.len)].map(|(k, v)| (k.to_string(), Json::from(v as usize)));
        let mut all = vec![("code".to_string(), self.code.into()), ("message".into(), self.msg.clone().into()), ("file".into(), file.into())];
        all.extend(at(&self.span));
        if let Some((s, text)) = &self.fix {
            let mut fix = at(s).to_vec();
            fix.push(("text".into(), text.clone().into()));
            all.push(("fix".into(), Json::Map(fix)));
        }
        Json::Map(all)
    }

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
