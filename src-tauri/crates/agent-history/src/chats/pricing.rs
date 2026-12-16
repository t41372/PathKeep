//! Versioned USD estimates for one response. The caller handles native charges
//! and attributes Claude iterations to their answering models.
use super::{facts::Tokens, record_facts::RecordFacts};

pub(crate) const VERSION: &str = "standard-2026-11-26";

/// One response has one price tier. A missing rate for any iteration leaves
/// its whole estimate unknown, while every model still receives its tokens.
pub(super) fn estimate_response(
    facts: &RecordFacts,
    model: Option<&str>,
    tokens: Tokens,
    priority: bool,
) -> Option<f64> {
    if facts.usd.is_some() {
        return None;
    }
    if tokens == Tokens::default() {
        return Some(0.);
    }
    if facts.local {
        return None;
    }
    let ctx = PriceContext {
        prompt_tokens: tokens.input + tokens.cache_read,
        claude_writes: tokens.cache_write,
        fast: facts.fast,
        us: facts.us,
        priority,
    };
    if facts.iterations.is_empty() {
        estimate(model, tokens, facts.hour_write, ctx)
    } else {
        facts
            .iterations
            .iter()
            .map(|item| {
                estimate(item.model.as_deref().or(model), item.tokens, item.hour_write, ctx)
            })
            .sum()
    }
}

/// Rates are USD per million tokens. Claude and OpenAI publish different
/// context thresholds, cache-write prices and speed tiers.
fn estimate(
    model: Option<&str>,
    tokens: Tokens,
    hour_write: i64,
    context: PriceContext,
) -> Option<f64> {
    if tokens == Tokens::default() {
        return Some(0.);
    }
    let model = model?;
    let amount = if model.starts_with("claude-") {
        claude(model, tokens, hour_write, context)?
    } else {
        openai(model, tokens, context)?
    };
    Some(amount / 1_000_000.)
}

#[derive(Clone, Copy)]
struct PriceContext {
    prompt_tokens: i64,
    claude_writes: i64,
    fast: bool,
    us: bool,
    priority: bool,
}

fn claude(model: &str, t: Tokens, hour_write: i64, ctx: PriceContext) -> Option<f64> {
    // Base input, cached-read multiplier, US regional pricing eligibility.
    // Output is 5× input on every listed Claude tier.
    let (base, read, regional) = match model {
        "claude-fable-5-2" | "claude-mythos-5-2" => (8., 0.025, true),
        "claude-fable-5-1" | "claude-mythos-5-1" => (10., 0.025, true),
        "claude-fable-5" | "claude-mythos-5" => (10., 0.1, true),
        "claude-opus-5-5" => (4., 0.05, true),
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6" => {
            (5., 0.1, true)
        }
        "claude-opus-4-5" | "claude-opus-4-5-20251101" => (5., 0.1, false),
        "claude-opus-4-1"
        | "claude-opus-4-1-20250805"
        | "claude-opus-4-0"
        | "claude-opus-4-20250514" => (15., 0.1, false),
        "claude-sonnet-5-5" => (2., 0.05, true),
        "claude-sonnet-5" => (2., 0.1, true),
        "claude-sonnet-4-6" => (3., 0.1, true),
        "claude-sonnet-4-5"
        | "claude-sonnet-4-5-20250929"
        | "claude-sonnet-4-0"
        | "claude-sonnet-4-20250514" => (3., 0.1, false),
        "claude-haiku-5-5" if ctx.prompt_tokens + ctx.claude_writes > 100_000 => (0.5, 0.1, true),
        "claude-haiku-5-5" => (0.1, 0.1, true),
        "claude-haiku-4-5" | "claude-haiku-4-5-20251001" => (1., 0.1, false),
        _ => return None,
    };
    let input = if ctx.fast {
        match model {
            "claude-fable-5-2" | "claude-mythos-5-2" | "claude-opus-5-5" | "claude-opus-5"
            | "claude-opus-4-8" => base * 2.,
            _ => return None,
        }
    } else {
        base
    };
    let geo = if regional && ctx.us { 1.1 } else { 1. };
    Some(
        input
            * geo
            * (t.input as f64
                + t.cache_read as f64 * read
                + (t.cache_write - hour_write) as f64 * 1.25
                + hour_write as f64 * 2.
                + t.output as f64 * 5.),
    )
}

enum ContextRates {
    ShortOnly,
    StandardLong,
    LongWithWrites,
}

fn openai(model: &str, t: Tokens, ctx: PriceContext) -> Option<f64> {
    use ContextRates::{LongWithWrites, ShortOnly, StandardLong};
    // Short-context input, cache read, output, priority multiplier, context tiers.
    let (input, read, output, priority, contexts) = match model {
        "gpt-6.2-astra" => (8., 0.4, 40., Some(2.), LongWithWrites),
        "gpt-6.2-sol" | "gpt-6.1-sol" => (2., 0.1, 10., Some(2.), LongWithWrites),
        "gpt-6-astra" => (10., 1., 50., Some(2.), LongWithWrites),
        "gpt-6.1-terra" => (1., 0.05, 5., Some(2.), LongWithWrites),
        "gpt-6-luna" => (0.1, 0.01, 0.5, Some(2.), LongWithWrites),
        "gpt-6-sol" => (2., 0.2, 10., Some(2.), LongWithWrites),
        "gpt-5.6-sol" => (4., 0.4, 20., Some(2.), LongWithWrites),
        "gpt-5.6-terra" => (2., 0.2, 12., Some(2.), LongWithWrites),
        "gpt-5.6-luna" => (0.2, 0.02, 1.2, Some(2.), LongWithWrites),
        "gpt-5.5" => (5., 0.5, 30., Some(2.5), StandardLong),
        "gpt-5.4" => (2.5, 0.25, 15., Some(2.), StandardLong),
        "gpt-5.4-mini" => (0.75, 0.075, 4.5, Some(2.), ShortOnly),
        "gpt-5.4-nano" => (0.2, 0.02, 1.25, None, ShortOnly),
        "gpt-5.3-codex" | "gpt-5.2" => (1.75, 0.175, 14., Some(2.), ShortOnly),
        "gpt-5.1" | "gpt-5" => (1.25, 0.125, 10., Some(2.), ShortOnly),
        "gpt-5.1-codex" | "gpt-5.1-codex-max" => (1.25, 0.125, 10., None, ShortOnly),
        "gpt-5-mini" => (0.25, 0.025, 2., Some(1.8), ShortOnly),
        "gpt-5-nano" => (0.05, 0.005, 0.4, None, ShortOnly),
        _ => return None,
    };
    let tier = if ctx.priority { priority? } else { 1. };
    if t.cache_write > 0 && !matches!(contexts, LongWithWrites) {
        return None;
    }
    let long = ctx.prompt_tokens > 272_000;
    if long && (matches!(contexts, ShortOnly) || ctx.priority && matches!(contexts, StandardLong)) {
        return None;
    }
    let prompt =
        t.input as f64 * input + t.cache_read as f64 * read + t.cache_write as f64 * input * 1.25;
    Some(
        tier * if long {
            prompt * 2. + t.output as f64 * output * 1.5
        } else {
            prompt + t.output as f64 * output
        },
    )
}
