//! Responsibilities: expose optional-AI search and report use of a previous completed model.
//! Not responsible for: result windows, database ownership or queues.
//! Failure modes: lexical fallback loses coverage; provider drift is hidden; tool pagination
//! is capped by its output page size. Tests: AI, agent-tool, code-mode and MCP suites.

use super::*;

/// The 50-row cap a page of search results has on the paths a person or a model reads
/// ([`semantic_search_history`]). Distinct from the paged retrieval API (the retrieval ceiling the
/// sandbox uses); see that doc for why the two paths differ. Mirrors `agent_tools::MAX_TOOL_ROWS`.
pub(super) const MODEL_FACING_ROW_CAP: u32 = 50;

/// One semantic-index lookup result together with any degradation notes.
///
/// Semantic search can legitimately fall back to lexical-only results. Keeping the notes
/// attached here prevents that honesty metadata from getting lost during score merging. `hits`
/// carries the hydrated semantic matches (one per unique page, most-recent visit) ready to merge
/// with lexical recall; it is empty when the index is absent/stale/empty (with a matching note).
///
/// Each note is carried as a stable [`AiSearchNote`] CODE, NOT English prose, so the
/// front end can localize it; the English sentence is derived from the code only on the MODEL-facing
/// path ([`ai_search_note_text`]).
#[derive(Debug, Default)]
#[cfg(test)]
pub(super) struct SemanticMatchReport {
    pub hits: Vec<AiSearchEntry>,
    pub notes: Vec<AiSearchNote>,
}

/// Runs the semantic/keyword history search pipeline with explicit fallback behavior.
///
/// This is the FE / worker entry (`search_ai_history`). It caps `limit` at [`MODEL_FACING_ROW_CAP`]:
/// the shared `search_history_internal` ceiling was raised to the paged retrieval API so the `run_code`
/// SANDBOX (which calls `search_history_internal` DIRECTLY, bypassing this wrapper) can fetch large
/// pages and aggregate them in-sandbox — but a model/UI-facing caller must NOT inherit that. Pre-change
/// this path was hard-capped at 50, and a search UI never needs a 1000-row page; it paginates instead.
pub async fn semantic_search_history(
    vault: &crate::Vault,
    paths: &ProjectPaths,
    config: &AppConfig,
    key: Option<&str>,
    provider: Option<&AiProviderRuntime>,
    request: &AiSearchRequest,
) -> Result<AiSearchResponse> {
    let mut bounded = request.clone();
    if let Some(limit) = bounded.limit {
        bounded.limit = Some(limit.min(MODEL_FACING_ROW_CAP));
    }
    search_history_internal(vault, paths, config, key, provider, &bounded).await
}

/// Fuses complete lexical and semantic rankings over canonical pages. Each list
/// contributes weight / (rrf_k + rank), with a configurable star boost. Facets
/// constrain canonical membership before rank assignment; cursors enumerate the
/// same pinned engine reader used for the first page.
pub(super) async fn search_history_internal(
    vault: &crate::Vault,
    paths: &ProjectPaths,
    config: &AppConfig,
    _key: Option<&str>,
    provider: Option<&AiProviderRuntime>,
    request: &AiSearchRequest,
) -> Result<AiSearchResponse> {
    if request.query.trim().is_empty()
        || matches!(request.sort.as_deref(), Some("oldest" | "newest"))
        || (provider.is_none() && crate::stars::load_starred_matcher(vault)?.is_empty())
    {
        super::search_pages::lexical_page(vault, request)
    } else {
        super::search_ranking::page(vault, paths, config, provider, request).await
    }
}

/// Stable, locale-independent match-reason CODE for browse-by-recency rows (blank-query path).
///
/// See the [module match-reason contract](#match-reason-codes) below: this tells BOTH audiences that
/// the row is one of the newest visits and carries no relevance ranking at all — the model's entry
/// point for date-range questions ("last Friday"), and the FE's "Most recent visit" caption.
pub(super) const MATCH_REASON_RECENT_VISIT: &str = "recent-visit";

/// Match-reason CODE for a page only the lexical (keyword/FTS) plane matched.
pub(super) const MATCH_REASON_LEXICAL: &str = "lexical";

/// Match-reason CODE for lexical matches enumerated in pure visit-date order.
///
/// Distinct from [`MATCH_REASON_LEXICAL`] because the ordering is chronological, not relevance: it
/// tells the model these rows are an EARLIEST-/latest-first enumeration of the keyword's matches (the
/// entry point for "when did I first browse X?") so it never reads them as a ranked top-K.
pub(super) const MATCH_REASON_LEXICAL_DATE_ORDERED: &str = "lexical-date-ordered";

/// Suffix appended to a base match-reason code when the starred boost promoted the row.
///
/// The composed value is `{base}+starred` (e.g. `lexical+semantic+starred`), so the base vocabulary
/// stays a single closed set and the favorite affordance needs no extra wire field.
pub(super) const MATCH_REASON_STARRED_SUFFIX: &str = "+starred";

// <a name="match-reason-codes"></a>
// ## `match_reason` is a stable CODE, not prose
//
// [`AiSearchEntry::match_reason`] carries one of the codes above — never an English sentence —
// because it has TWO audiences with opposite needs:
//
// - MODEL-facing: the agent-tool summaries ([`super::agent_tools`]), the `run_code` row shape
//   ([`super::code_mode`]), the assistant preamble in this module, and the MCP search item all quote
//   the value verbatim into the model's context. A short stable token is as legible to the model as
//   prose and cannot drift between call sites.
// - USER-facing: the Explorer Smart-search surface renders it as the mono caption under EVERY ranked
//   result (`paperSearchEntryFromAiSearchItem` → `PaperSearchResult`). While this field held English
//   prose, every zh-CN/zh-TW user read English on every row.
//
// The front end resolves each code through its i18n catalog (`aiMatchReason*` in the `explorer`
// namespace, `+starred` handled as a suffix) and falls back to printing an UNKNOWN code verbatim, so
// adding a code here degrades to a visible token rather than a silently wrong translation. Codes are
// therefore additive-only: renaming one is a breaking wire change that must land with the catalog.

/// Embeds the query, scores every vector of the serving index and gives each page of the search's
/// scope the best score of its url rows, for the semantic-only tests.
#[cfg(test)]
pub(super) async fn semantic_matches(
    vault: &crate::Vault,
    paths: &ProjectPaths,
    _config: &AppConfig,
    _key: Option<&str>,
    provider: &AiProviderRuntime,
    request: &AiSearchRequest,
) -> Result<SemanticMatchReport> {
    super::search_ranking::semantic_page(vault, paths, provider, request).await
}

/// Why `serving` can't score a query vector of `dimension` made by `provider`, if it can't: the
/// vector has another length, or the index was made with another service or dimension setting,
/// so the scores would be noise. Search then matches words only, with this note.
pub(super) fn serving_drift(
    serving: &super::page_vectors::Serving,
    provider: &AiProviderRuntime,
    dimension: usize,
) -> Option<AiSearchNote> {
    if dimension != serving.generation.dimension {
        return Some(AiSearchNote::ConfigDriftDimension);
    }
    if !serving.generation.matches(&provider.config) {
        return Some(AiSearchNote::ConfigDriftFingerprint);
    }
    None
}

/// Resolves optional `"YYYY-MM-DD"` date filters on the request to the Unix-millisecond range
/// `list_history` expects. Unparseable dates are silently ignored (the user-typed a bad date).
pub(super) fn resolve_date_filter_ms(request: &AiSearchRequest) -> (Option<i64>, Option<i64>) {
    let start_ms = request
        .start_date
        .as_deref()
        .and_then(crate::utils::date_str_to_unix_ms_range)
        .map(|(start, _)| start);
    let end_ms = request
        .end_date
        .as_deref()
        .and_then(crate::utils::date_str_to_unix_ms_range)
        .map(|(_, end)| end);
    (start_ms, end_ms)
}

/// Converts one lexical history row into the public AI search entry shape.
pub(super) fn history_entry_to_search_entry(
    item: &HistoryEntry,
    score: f32,
    reason: &str,
) -> AiSearchEntry {
    AiSearchEntry {
        history_id: item.id,
        profile_id: item.profile_id.clone(),
        url: item.url.clone(),
        title: item.title.clone(),
        domain: item.domain.clone(),
        visited_at: item.visited_at.clone(),
        score,
        match_reason: reason.to_string(),
        // The honest snippet (REACH-C3): carry whatever capped excerpt the hydration attached. The
        // lexical reader sets this for keyword hits; `load_visit_rows` sets it for semantic/hybrid hits;
        // every other hydration leaves it `None`, so non-enriched pages get no snippet (the band +
        // reason carry the "why").
        enrichment_excerpt: item.enrichment_excerpt.clone(),
    }
}
