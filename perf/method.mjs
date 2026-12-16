/**
 * How a sample is taken, so runs are compared only with runs measured the same way: changing
 * the measuring moves the numbers with no change to the app (`performance-tracking.md` §5).
 *
 * 1: Playwright traced every measured sample (screenshots and DOM snapshots of each step).
 * 2 (2026-12-14): measured samples run bare, and the trace comes from an extra sample whose
 *    numbers are dropped. The tracing had made the screens heaviest on rendering 10–28 %
 *    slower (Insights overview 693 → 888 ms warm, three rounds each way, ranges apart).
 */
export const METHOD = 2
