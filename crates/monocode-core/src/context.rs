//! Context-window accounting, matching sessions/model/contextUsage.ts.
use crate::provider::Kind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The environment variable Claude Code reads for the size at which it auto-compacts. It takes a
/// plain token count (`400000`) or a `k`/`M` suffix (`400k`, `1M`) since Claude Code 2.1.334.
pub const COMPACT_WINDOW_ENV: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";

/// Where Claude Code auto-compacts a conversation. Its own default on current 1M models is near
/// 400K, so the meter has to measure against that and not against the 1M the model could hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompactWindow {
    /// Compact near 400K tokens (Claude Code's own default on 1M models).
    #[default]
    Standard,
    /// Compact only near the model's full window (1M).
    Full,
}
impl CompactWindow {
    pub const STANDARD_TOKENS: u64 = 400_000;
    pub const FULL_TOKENS: u64 = 1_000_000;
    pub fn tokens(self) -> u64 {
        match self {
            Self::Standard => Self::STANDARD_TOKENS,
            Self::Full => Self::FULL_TOKENS,
        }
    }
    /// The id saved in settings and sent over the web protocol.
    pub fn id(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Full => "full",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "standard" => Some(Self::Standard),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "400K",
            Self::Full => "1M",
        }
    }
    /// The value of [`COMPACT_WINDOW_ENV`].
    pub fn env_value(self) -> String {
        self.tokens().to_string()
    }
}

/// How full a conversation is against the size where its harness compacts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub used: u64,
    /// Tokens at which the harness compacts. Equals `max` when it only compacts at the window.
    pub threshold: u64,
    /// The model's whole window.
    pub max: u64,
}
impl Meter {
    /// Use against the compact threshold, 0 to 1.
    pub fn ratio(self) -> f32 {
        if self.threshold == 0 {
            return 0.;
        }
        (self.used as f64 / self.threshold as f64).min(1.) as f32
    }
    /// Where the threshold sits on a bar that spans the whole window, 0 to 1. None when the
    /// threshold is the window itself, so there is nothing to mark.
    pub fn tick(self) -> Option<f32> {
        (self.threshold < self.max && self.max > 0)
            .then_some((self.threshold as f64 / self.max as f64) as f32)
    }
    /// "351K / 400K before compact · max 1M", or "351K / 200K tokens" without a separate threshold.
    pub fn detail(self) -> String {
        let used = format_tokens(self.used);
        if self.tick().is_some() {
            format!(
                "{used} / {} before compact · max {}",
                format_tokens(self.threshold),
                format_tokens(self.max)
            )
        } else {
            format!("{used} / {} tokens", format_tokens(self.max))
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub used: u64,
    pub window: Option<u64>,
}
impl Usage {
    pub fn ratio(self) -> Option<f32> {
        self.window
            .filter(|w| *w > 0)
            .map(|w| (self.used as f64 / w as f64).min(1.) as f32)
    }
    /// The meter against where `kind` compacts under `choice`. Only Claude Code compacts below the
    /// window; the other harnesses keep measuring against the whole window. None until the window is known.
    pub fn meter(self, kind: Kind, choice: CompactWindow) -> Option<Meter> {
        let max = self.window.filter(|w| *w > 0)?;
        let threshold = if kind == Kind::Claude {
            choice.tokens().min(max)
        } else {
            max
        };
        Some(Meter {
            used: self.used,
            threshold,
            max,
        })
    }
    pub fn merge(&mut self, used: Option<u64>, window: Option<u64>) {
        if let Some(used) = used {
            self.used = used;
        }
        if let Some(window) = window.filter(|w| *w > 0) {
            self.window = Some(window);
        }
    }
}

pub fn claude_used(usage: &Value) -> Option<u64> {
    let used = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
    ]
    .iter()
    .map(|key| usage[key].as_u64().unwrap_or(0))
    .sum();
    (used > 0).then_some(used)
}

pub fn format_tokens(count: u64) -> String {
    let (value, suffix) = if count >= 1_000_000 {
        (count as f64 / 1_000_000., "M")
    } else if count >= 1000 {
        (count as f64 / 1000., "K")
    } else {
        return count.to_string();
    };
    if value < 10. {
        format!(
            "{}{suffix}",
            format!("{value:.1}")
                .trim_end_matches('0')
                .trim_end_matches('.')
        )
    } else {
        format!("{value:.0}{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(used: u64, window: u64) -> Usage {
        Usage {
            used,
            window: Some(window),
        }
    }

    #[test]
    fn claude_measures_against_the_compact_window_not_the_model_window() {
        let meter = usage(351_000, 1_000_000)
            .meter(Kind::Claude, CompactWindow::Standard)
            .unwrap();
        assert_eq!((meter.threshold, meter.max), (400_000, 1_000_000));
        assert_eq!(meter.detail(), "351K / 400K before compact · max 1M");
        assert!((meter.ratio() - 0.8775).abs() < 1e-3);
        assert!((meter.tick().unwrap() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn the_full_choice_compacts_at_the_model_window() {
        let meter = usage(351_000, 1_000_000)
            .meter(Kind::Claude, CompactWindow::Full)
            .unwrap();
        assert_eq!(meter.threshold, 1_000_000);
        assert_eq!(meter.tick(), None);
        assert_eq!(meter.detail(), "351K / 1M tokens");
    }

    #[test]
    fn a_small_window_is_never_raised_to_the_choice() {
        let meter = usage(10_000, 200_000)
            .meter(Kind::Claude, CompactWindow::Standard)
            .unwrap();
        assert_eq!(meter.threshold, 200_000);
        assert_eq!(meter.tick(), None);
    }

    #[test]
    fn other_harnesses_keep_the_whole_window() {
        for kind in [Kind::Codex, Kind::Pi] {
            let meter = usage(100_000, 272_000)
                .meter(kind, CompactWindow::Standard)
                .unwrap();
            assert_eq!((meter.threshold, meter.max), (272_000, 272_000));
            assert_eq!(meter.detail(), "100K / 272K tokens");
        }
    }

    #[test]
    fn no_meter_before_the_window_is_known() {
        assert!(Usage::default()
            .meter(Kind::Claude, CompactWindow::Standard)
            .is_none());
    }

    #[test]
    fn the_choice_round_trips_and_names_the_env_value() {
        for choice in [CompactWindow::Standard, CompactWindow::Full] {
            assert_eq!(CompactWindow::from_id(choice.id()), Some(choice));
            assert_eq!(
                serde_json::to_value(choice).unwrap(),
                serde_json::json!(choice.id())
            );
        }
        assert_eq!(CompactWindow::Standard.env_value(), "400000");
        assert_eq!(CompactWindow::Full.env_value(), "1000000");
        assert_eq!(CompactWindow::from_id("huge"), None);
    }
}
