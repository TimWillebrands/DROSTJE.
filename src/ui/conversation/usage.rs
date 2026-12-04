use crate::app::SpendStatus;
use crate::harness::{ContextUsage, LimitWindow, TokenSpend, UsageLimit};
use gpui_kit::{
    component::{ActiveTheme, Sizable, h_flex, progress::ProgressCircle, tooltip::Tooltip},
    *,
};
use std::time::{Duration, SystemTime};

const USAGE_WARNING_PERCENT: f32 = 80.;

pub(super) fn usage_meters(
    context: Option<ContextUsage>,
    limits: &[UsageLimit],
    now: SystemTime,
    cx: &App,
) -> Vec<AnyElement> {
    let tone = |percent: f32| {
        if percent >= USAGE_WARNING_PERCENT {
            cx.theme().warning
        } else {
            cx.theme().muted_foreground
        }
    };
    let mut meters = Vec::new();
    if let Some(usage) = context {
        let percent = context_percent(usage);
        let tooltip = format!(
            "Context: {} of {} tokens",
            compact_tokens(usage.used_tokens),
            compact_tokens(usage.max_tokens)
        );
        meters.push(
            h_flex()
                .id("context-usage")
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(tone(percent))
                .child(
                    ProgressCircle::new("context-usage-ring")
                        .xsmall()
                        .color(tone(percent))
                        .value(percent)
                        .accessibility_label(tooltip.clone()),
                )
                .child(format!("{percent:.0}%"))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .into_any_element(),
        );
    }
    for limit in limits {
        let tooltip = limit_description(limit, now);
        meters.push(
            div()
                .id(window_label(limit.window))
                .flex_shrink_0()
                .text_xs()
                .text_color(tone(limit.percent_used))
                .child(format!(
                    "{} {:.0}%",
                    window_label(limit.window),
                    limit.percent_used
                ))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .into_any_element(),
        );
    }
    meters
}

pub(super) fn spend_meter(status: SpendStatus, harness: &str, cx: &App) -> AnyElement {
    let (label, tooltip) = spend_text(status, harness);
    div()
        .id("token-spend")
        .test_support()
        .flex_shrink_0()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .into_any_element()
}

pub(in crate::ui) fn spend_label(status: SpendStatus) -> String {
    match status {
        SpendStatus::NoneYet => "– tok".into(),
        SpendStatus::Complete(tokens) => tokens_label(tokens.total(), false),
        SpendStatus::Partial(tokens) => tokens_label(tokens.total(), true),
        SpendStatus::Unavailable => "tok n/a".into(),
    }
}

pub(in crate::ui) fn tokens_label(total: u64, at_least: bool) -> String {
    format!(
        "{}{} tok",
        compact_tokens(total),
        if at_least { "+" } else { "" }
    )
}

pub(in crate::ui) fn spend_text(status: SpendStatus, harness: &str) -> (String, String) {
    let tooltip = match status {
        SpendStatus::NoneYet => "Token spend: none reported yet".into(),
        SpendStatus::Complete(tokens) => format!(
            "Token spend: {} tokens\n{}",
            compact_tokens(tokens.total()),
            spend_breakdown(tokens)
        ),
        SpendStatus::Partial(tokens) => format!(
            "Token spend: at least {} tokens\nPartial: spend from before the Conversation resumed, or that {harness} didn't report, isn't counted\n{}",
            compact_tokens(tokens.total()),
            spend_breakdown(tokens)
        ),
        SpendStatus::Unavailable => {
            format!("Token spend unavailable: {harness} doesn't report tokens spent")
        }
    };
    (spend_label(status), tooltip)
}

fn spend_breakdown(tokens: TokenSpend) -> String {
    let detail = |parts: &[(&str, Option<u64>)]| {
        let parts: Vec<String> = parts
            .iter()
            .filter_map(|(label, value)| Some(format!("{label} {}", compact_tokens((*value)?))))
            .collect();
        if parts.is_empty() {
            String::new()
        } else {
            format!(" ({})", parts.join(", "))
        }
    };
    format!(
        "Input {}{}\nOutput {}{}",
        compact_tokens(tokens.input),
        detail(&[
            ("cache read", tokens.cache_read),
            ("cache write", tokens.cache_write)
        ]),
        compact_tokens(tokens.output),
        detail(&[("reasoning", tokens.reasoning)]),
    )
}

fn context_percent(usage: ContextUsage) -> f32 {
    (usage.used_tokens as f64 * 100. / usage.max_tokens.max(1) as f64).clamp(0., 100.) as f32
}

fn window_label(window: LimitWindow) -> &'static str {
    match window {
        LimitWindow::FiveHour => "5h",
        LimitWindow::SevenDay => "7d",
    }
}

fn limit_description(limit: &UsageLimit, now: SystemTime) -> String {
    let window = match limit.window {
        LimitWindow::FiveHour => "5-hour limit",
        LimitWindow::SevenDay => "7-day limit",
    };
    let reset = match limit.resets_at.map(|at| at.duration_since(now)) {
        Some(Ok(remaining)) => format!(", resets in {}", compact_duration(remaining)),
        Some(Err(_)) => ", reset due".to_owned(),
        None => String::new(),
    };
    format!("{window}: {:.0}% used{reset}", limit.percent_used)
}

fn compact_tokens(tokens: u64) -> String {
    let (value, unit) = match tokens {
        0..1_000 => return tokens.to_string(),
        1_000..1_000_000 => (tokens as f64 / 1_000., "k"),
        _ => (tokens as f64 / 1_000_000., "M"),
    };
    let text = if value < 10. {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
}

fn compact_duration(duration: Duration) -> String {
    let minutes = duration.as_secs() / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ContextUsage, Duration, LimitWindow, SpendStatus, SystemTime, TokenSpend, UsageLimit,
        compact_duration, compact_tokens, context_percent, limit_description, spend_text,
    };

    #[test]
    fn token_spend_reads_compactly_with_its_breakdown_and_status_wording() {
        let tokens = TokenSpend {
            input: 108_000,
            output: 4_400,
            cache_read: Some(96_000),
            cache_write: Some(2_500),
            reasoning: None,
        };
        assert_eq!(
            spend_text(SpendStatus::Complete(tokens), "Claude Code"),
            (
                "112k tok".to_owned(),
                "Token spend: 112k tokens\nInput 108k (cache read 96k, cache write 2.5k)\nOutput 4.4k"
                    .to_owned()
            )
        );
        let (label, tooltip) = spend_text(SpendStatus::Partial(tokens), "Codex");
        assert_eq!(label, "112k+ tok");
        assert!(tooltip.starts_with("Token spend: at least 112k tokens\nPartial: "));
        assert!(tooltip.contains("that Codex didn't report"));
        assert_eq!(
            spend_text(SpendStatus::NoneYet, "OMP"),
            (
                "– tok".to_owned(),
                "Token spend: none reported yet".to_owned()
            )
        );
        assert_eq!(
            spend_text(SpendStatus::Unavailable, "OpenCode"),
            (
                "tok n/a".to_owned(),
                "Token spend unavailable: OpenCode doesn't report tokens spent".to_owned()
            )
        );
        let reasoning = TokenSpend {
            input: 900,
            output: 50,
            cache_read: None,
            cache_write: None,
            reasoning: Some(20),
        };
        assert_eq!(
            spend_text(SpendStatus::Complete(reasoning), "Pi").1,
            "Token spend: 950 tokens\nInput 900\nOutput 50 (reasoning 20)"
        );
    }

    #[test]
    fn usage_figures_read_compactly() {
        assert_eq!(compact_tokens(950), "950");
        assert_eq!(compact_tokens(1_000), "1k");
        assert_eq!(compact_tokens(8_450), "8.4k");
        assert_eq!(compact_tokens(84_000), "84k");
        assert_eq!(compact_tokens(1_000_000), "1M");
        assert_eq!(compact_duration(Duration::from_secs(59)), "0m");
        assert_eq!(
            compact_duration(Duration::from_secs(2 * 3600 + 14 * 60)),
            "2h 14m"
        );
        assert_eq!(
            compact_duration(Duration::from_secs(3 * 86_400 + 4 * 3600)),
            "3d 4h"
        );
        let context = |used_tokens| ContextUsage {
            used_tokens,
            max_tokens: 200_000,
        };
        assert_eq!(context_percent(context(84_000)), 42.);
        assert_eq!(context_percent(context(250_000)), 100.);

        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let limit = |resets_at| UsageLimit {
            window: LimitWindow::FiveHour,
            percent_used: 23.4,
            resets_at,
        };
        assert_eq!(
            limit_description(&limit(Some(now + Duration::from_secs(90 * 60))), now),
            "5-hour limit: 23% used, resets in 1h 30m"
        );
        assert_eq!(
            limit_description(&limit(Some(now - Duration::from_secs(1))), now),
            "5-hour limit: 23% used, reset due"
        );
        assert_eq!(
            limit_description(&limit(None), now),
            "5-hour limit: 23% used"
        );
    }

    #[cfg(feature = "runtime-qa")]
    #[gpui_kit::test]
    fn usage_meters_render_only_reported_figures(cx: &mut gpui_kit::TestAppContext) {
        use super::usage_meters;
        cx.update(gpui_kit::init);
        let now = SystemTime::UNIX_EPOCH;
        let limits = [
            UsageLimit {
                window: LimitWindow::FiveHour,
                percent_used: 23.,
                resets_at: None,
            },
            UsageLimit {
                window: LimitWindow::SevenDay,
                percent_used: 91.,
                resets_at: None,
            },
        ];
        cx.update(|cx| {
            assert!(usage_meters(None, &[], now, cx).is_empty());
            assert_eq!(usage_meters(None, &limits, now, cx).len(), 2);
            let context = ContextUsage {
                used_tokens: 84_000,
                max_tokens: 200_000,
            };
            assert_eq!(usage_meters(Some(context), &limits, now, cx).len(), 3);
        });
    }

    #[cfg(feature = "runtime-qa")]
    #[gpui_kit::test]
    fn token_spend_renders_every_status_in_both_themes(cx: &mut gpui_kit::TestAppContext) {
        use super::spend_meter;
        use gpui_kit::{
            AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render,
            TestSupportExt, Window,
            component::{Root, Theme, ThemeMode, h_flex},
            div,
            test::TestWindowExt,
        };
        struct SpendRow;
        impl Render for SpendRow {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let tokens = TokenSpend {
                    input: 1_000,
                    output: 10,
                    ..Default::default()
                };
                h_flex().children(
                    [
                        ("none-yet", SpendStatus::NoneYet, "OMP"),
                        ("complete", SpendStatus::Complete(tokens), "Codex"),
                        ("partial", SpendStatus::Partial(tokens), "Claude Code"),
                        ("unavailable", SpendStatus::Unavailable, "OpenCode"),
                    ]
                    .map(|(scope, status, harness)| {
                        div()
                            .id(scope)
                            .test_support()
                            .child(spend_meter(status, harness, cx))
                    }),
                )
            }
        }
        cx.update(gpui_kit::init);
        let window = cx.add_window(|window, cx| {
            let row = cx.new(|_| SpendRow);
            Root::new(row, window, cx)
        });
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            cx.update_window(window.into(), |_, window, cx| {
                Theme::change(mode, Some(window), cx);
                window.render_frame(cx);
                for scope in ["none-yet", "complete", "partial", "unavailable"] {
                    assert!(
                        window.within(scope).find("token-spend").visible(),
                        "{scope} in {mode:?}"
                    );
                }
            })
            .unwrap();
        }
    }
}
