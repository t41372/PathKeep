# INTELLIGENCE — 洞察

> 從 [vision-and-requirements.md](../vision-and-requirements.md) 抽出。  
> Intelligence 是建立在 Archive 夠好的基礎上的增值層。  
> AI 功能已由 AI redesign 2026 program 交付並 reachable；整個 AI 面 **預設關閉、consent-gated**，沒有 AI 時 deterministic intelligence 仍完整可用。
>
> **2026-06-22 AI shipped note（取代下方所有 v0.1/v0.2 deferral）：** AI redesign 2026 program（W-AI-1..9）已交付：streaming external LLM chat、durable agent harness、in-app（model2vec static）+ external embedding（2026-10-09 移除 candle Qwen3 層；2026-10-16 用戶決定不內建推理引擎，contextual 模型走外部服務）、`FlatVectorIndex` 語義/混合檢索（RRF + bounded starred boost + `is:starred` facet）、code-mode（Wasmtime + Javy 沙箱）、MCP 對外面、skills、site content-fetch enrichment。下方 2026-04/05 寫下的「AI Assistant / embedding / semantic / MCP / readable-content 全部 deferred、UI 必須顯示 `Coming in v0.3`」結論**已過時，不再適用**——這些 surface 現在已 reachable，但 **off by default + consent-gated**（master `ai.enabled` + 各 sub-flag）。安全邊界與 threat model 見 [ai-security-posture.md](../architecture/ai-security-posture.md)。
>
> **2026-04-15 truth note:** deterministic baseline 已由 [core-intelligence-ultimate-design.md](core-intelligence-ultimate-design.md) 正式接管；[deterministic-intelligence.md](deterministic-intelligence.md) 與 [ADR-006](../architecture/decisions/006-deterministic-intelligence-boundary.md) 保留為它的歷史與 trade-off 背景。這份文檔現在描述 optional AI / assistant / MCP / semantic runtime / queue review 的 shipping contract；任何殘留的 deterministic insights / session / dwell / embedding-first baseline wording，都屬 legacy 敘述，不再是 accepted source of truth。
>
> **2026-04-13 current-state note:** 如果你現在要重新盤點 repo 裡 intelligence 的真實 shipped surface、前後端實作狀態、以及哪些設計文檔已經混入 legacy 描述，請先讀 [intelligence-current-state.md](intelligence-current-state.md)。它是目前給設計師與產品盤點用的白話總表。

---

## 0. 2026-10 介面對照

M18 redesign（2026-10-02）換掉了整個前端。下文的後端行為不變；提到舊頁面的地方對照如下（畫面細節見 [screens-and-nav.md](../design/screens-and-nav.md)）：

| 舊頁面 / 元件                                                  | 現在                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| -------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Explorer 的 keyword / semantic / hybrid recall                 | History 的搜尋方式：全文 / Regex / 語意。語意走 `search_ai_history`，條件是 `ai.enabled`、`semanticIndexEnabled` 都開；沒有可用索引時退回全文並提示                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Assistant（`/assistant`）                                      | Ask（`/ask`）：串流回答、可展開思考與搜尋次數、引用頁面連回 History、停止 / 重試 / 複製（模型搜尋完卻沒寫出回答時，該輪寫「模型沒有寫出回答就停了」，照樣列出找到的頁面與「重新回答」，2026-10-25 `noAnswer`）、對話清單（改名、匯出成 Markdown、刪除；匯出時跳出系統的儲存對話框〔預設「下載」〕，存在使用者選的地方，有標題、每一問一答與每個回答用到的頁面〔連結與造訪時間〕，不含思考與搜尋過程，2026-10-13）                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `/intelligence` 與 day / domain / query-family / refind… 路由  | Insights（`/browsing/insights`，全部時間（預設）/ 1 年 / 90 天 / 30 天 / 7 天 / 自訂，可只看一個瀏覽器設定檔）：KPI 列；瀏覽走勢、哪類網站、熱門網站；「什麼時候」：節奏（平日 / 週末每天平均、最忙的時段）、新網站；「搜尋」：查過的事（有搜尋向量時）、常搜尋與常重開的頁面、在哪裡搜尋、搜尋什麼、搜尋得怎麼樣、試了好幾次的搜尋、搜尋最後到了哪裡、比較過的頁面；「規律」：回頭再看的事、習慣、在網站之間怎麼走、探索還是專注、各瀏覽器對比。每個範圍都先讀 primary、再讀 secondary 兩批（§M4-A）。Drill-in：`/browsing/insights/day/:date`、`/browsing/insights/site/:domain`、`/browsing/insights/search/:query`（以搜尋字為準，合併各設定檔的 query family）、`/browsing/insights/page/:url`；session 與 trail 在 day / search 裡展開，不是獨立路由。沒有 Insight Access、compare-set、path-flow 路由：比較過的頁面連到它的搜尋、那天與每一頁 |
| Dashboard 的 On This Day、Browsing Rhythm、threads             | Home 的 On this day、「你的一年」日曆熱力圖、「常回來的主題」（reopened investigations，90 天）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Settings 的 AI provider editor                                 | Settings → AI 的「AI 服務」列與新增對話框（onboarding 第 6 步共用同一張表單）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Integrations 的 MCP / skill artifact review                    | Settings → AI 的「MCP 伺服器」開關；開啟後顯示可複製的 MCP 指令。沒有 JSON / skill markdown 預覽                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Jobs、Maintenance 的 derived-state 面板、sidebar footer 工作條 | Settings → Background work（佇列、暫停 / 恢復、併發數、重試 / 取消、重建洞察、清除洞察資料）。語意索引的下載 / 建索引進度與「重建搜尋索引」仍在 Settings → AI                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| 共享 profile scope                                             | Insights 與其 drill-in 有自己的設定檔篩選（`?profile=`，2026-10-08 起）；Ask 一律是整個 archive；History 只能依瀏覽器種類篩選                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |

2026-10 介面沒有做到、但下文仍要求的（待用戶決定補或改）：

- §1 沒有獨立的 hybrid 選項（History 只有「語意」）。provider / model / index state 已在 History 顯示（2026-10-04）：語意搜尋可用時結果數下方寫出 provider 與模型、已索引頁數、更新時間與是否過期；不可用時按鈕提示與同一行說明原因（`disabled`、`rebuilding`、`queued`、`paused`、`empty`、`degraded`、`blocked`）並說明現在是全文結果，連到 Settings → AI。
- §2 assistant 的 `queued` / `insufficient-evidence` 狀態與 `jobId` / `runId` 顯示、共享 profile scope、seeded prompt 以外的修復入口。Ask 有四個範例問題與「去 Settings → AI」。
- §3 Integrations 的 generated-artifact review（MCP JSON、skill markdown、consent summary）。
- §4 Insights 的 V1 洞察卡：2026-10 補上 Threads（回頭再看的事）、Explore vs Exploit（探索還是專注，只用 breadth index 與新網站數；discovery rate 在合成資料上幾乎全為 0，沒有做成卡）、Habits、多瀏覽器對比，以及 day / site / search / page drill-in；每張卡有 freshness（`meta.state` 為 stale 時顯示「更新中」並輪詢，degraded / disabled 顯示「部分可用」與原因：`stateReasonCode` 換成使用者語言的句子，沒有對應句子的代碼顯示通用的一句，英文 `stateReason` 只留給記錄與診斷）與 ⓘ 說明（計算時間、日期範圍、算法），重開頁面的 drill-in 列出分數的每個訊號與權重。仍沒做、原因是後端沒有可信的資料：Open Loops（沒有命令）；Search effectiveness 與 Friction（每條 trail 只有一個 query，`avgReformulations` 恆為 0，friction 恆為空）；Source Role Map（`get_stable_sources` 是整段歷史的計數、每個設定檔一列、從不輸出 `entry`）；Periodic Summaries / Topic Timeline / Query Ladder / Contrastive Summary（沒有 2026-10 介面）。scope 標示：Insights 的設定檔篩選選中某個設定檔時，選單上就寫著它；沒選時是所有瀏覽器。2026-10-08 起 `WORK-INSIGHTS-RESTORE-2026-10` 補回：KPI 的新網站 / 深入瀏覽 / 重新打開的頁面、熱門網站前 40 與排序、節奏下的平日 / 週末與最忙時段、新網站走勢、在哪裡搜尋、搜尋什麼、搜尋得怎麼樣（search effectiveness，改寫次數在 trail 修正後才有意義）、試了好幾次的搜尋（friction）、搜尋最後到了哪裡（取代 stable sources 的舊定義）、比較過的頁面（compare sets）、在網站之間怎麼走（path flows，不計來回）、day 頁的回來再看的頁面。刻意沒補回的見 `screens-and-nav.md` §Insights。
- §6 Job Queue 的使用者控制：2026-10-04 起在 Settings → Background work（隊列數、執行中與最近完成 / 失敗的工作、進度、暫停 / 恢復、併發 1–4、單筆重試 / 取消、手動「重建洞察」與「立即抓取」網頁摘要）。沒有：一次重排全部失敗任務、清理失敗任務（後端沒有批次命令）、前景「立即執行」(`run_ai_queue_jobs` 會在一次 IPC 內跑完工作，索引建置可長達數分鐘，所以不接)。最近工作目前顯示第一頁；Turso 後端另提供 continuation cursor 與完整工作列表命令。
- 搜尋 tuning：2026-10-04 起在 Settings → AI「搜尋排序」（RRF `k`、文字 / 意思權重、加星加分；預設值、範圍、說明、恢復預設值；範圍與 `normalize_search_knobs` 一致）。

---

## Turso storage contracts (2026-10)

AI queue state and embedding metadata use the session's `Vault` in `Db::Intelligence`;
vectors remain in their documented sidecars. Queue recovery returns abandoned claims to
pending without repeating completed jobs. Semantic indexing and the other local queues
retain full coverage. Working-set scoring determines priority and `limit` is a batch size.

A page-summary pass works through the eligible canonical pages in ranked
batches and ends when each has had one turn. The first open after an upgrade
with summaries enabled takes only pages never tried. Turning summaries on or
pressing Fetch now also takes older results whose retry time has passed or
whose extractor version changed. A result from this pass cannot be fetched
again in it, even if the pass lasts longer than the retry window. A committed
result can still be published to search without another request.

Backups and history imports use new visit IDs to offer pages, including
revisits. Once the pass ends, a failed page gets another turn only when due
and brought in by a new visit or included in a new deliberate pass. A retry
date alone never starts work. Opening an idle archive checks the visit cursor.
Open, unlock and resume continue unfinished work without a status poll.
The worker ranks by stars, annotations, recency and visit frequency.
A batch holds up to 2,000 pages. Publishing stored results locally uses no
site slots. A missing route leaves the page untried and pauses work for
30 seconds.

- Each site gets at most 120 places, and the worker ranks again at most every 15 minutes while the queued sites must wait, or immediately when the batch empties and work remains.
- After ten unanswered requests in a row to ten different sites, the worker keeps the results and waits ten minutes, then repeats the wait after each further unanswered request until it receives any HTTP response.
- Only HTTPS pages enter a pass or a visit update, and existing results for other addresses stay stored.

Cancel all stops the current fetch and ends the pass. It records the latest
visit ID so only pages visited after cancellation enter automatically. Fetch
now or switching off and on restores archive-wide selection. Switching off
also stops work on future visits. Restore and move import bring the saved
switch along. When it is off, earlier pending work is immediately ineligible.
Stored summaries and finished outcomes survive cancellation and disabling.

A `content-fetch` checkpoint in state `tracking` stores small continuation
values in `intelligence_jobs.artifact_json` with the queue writes. These include
the pass start and scope, visit cursor, cancellation cutoff, count outside the
batch, site count and last selection time. Tasks adds the count outside the
batch to live jobs, so one task remains active between batches. The sequence
of sites without replies lives only in memory for the open archive. A queue
without a checkpoint starts a pass when enabled, including on upgrade from v0.5.0.

A temporary `pruning` row marks the end of a discarded queue on cancellation,
disable or upgrade from an oversized queue. Queued and pre-archive rows below
its ID are invisible. New offers get IDs above it. Background cleanup deletes
up to 256 old rows per write and the marker last. It resumes after interruption
without delaying other open work. Neither record changes the schema. Older
readers do not know the cutoff and can still see physical jobs until cleanup
finishes. Both records follow the queue through snapshots and encryption
changes. Move files omit the derived queue and wipe removes it.

The Background tasks page shows the Insights and AI job histories separately. Individual page
fetches are excluded from the Insights list and counts. Each list
shows the newest five and unfolds to every job, read 50 at a time from `list_ai_jobs` /
`list_intelligence_jobs` as it scrolls, windowed, with its loading, end and failure states.
While a queue works, every page read so far is read again every 2 s, so a job shows its
current state wherever it is; folding the list drops all but the first page. The AI queue
pages by job id. The Insights queue pages by `intelligence_jobs.list_order`, set when a job is
added or deliberately queued again (enqueued again under its dedupe key, tried again) and never
while it runs or finishes: it used to page by `updated_at`, which a job changes every time it
reports progress, so a list read while the queue ran skipped some jobs and showed others twice.
A rebuild reuses its row, and `list_order` brings it to the top when it is queued again.

Enrichment candidates come from native canonical pages, including pages with no visit.
`awaiting_archive` jobs are offered again once their page exists. The cache is keyed by
canonical URL and content source; a stored fetch result survives interruption between cache
storage and Archive publication and is replayed without another fetch. Later URL variants
reuse the same content. Existing fetch consent and transport behavior are unchanged.

Agent intelligence reports and annotations expose `output_cursor` fragments when the whole
JSON cannot fit one response. Notes retain their full text. Fragment cursors pin the content
revision; changed content requests a restart. Deterministic list/detail DTO changes and all
continuation fields are listed in the [area-4 contract report](../architecture/research/2026-10-turso-area4.md).

## 1. 語義搜尋（Semantic Search）

語意索引的檔案不會因為關掉語意搜尋或換模型就馬上消失：關掉時整份留在磁碟上（14.4M 造訪時 4–59 GB）；換模型時，舊模型的完整索引要等新模型的索引建好才刪掉；從 PathKeep 0.5 升級上來的，還有 0.5 留下的索引。大小一律是 AI 狀態的 `semanticSidecarBytes`（所有模型、所有世代的檔案）。逐個查看、勾選刪除走 `review_semantic_indexes` → 確認 → `delete_semantic_indexes`（[命令與拒絕原因](../architecture/desktop-command-surface.md#review-and-delete-semantic-indexes)），語意搜尋開著也能用；一次釋放每個模型的索引只在語意搜尋關著時，走 `preview_free_semantic_index` → 確認 → `free_semantic_index`（[命令與拒絕原因](../architecture/desktop-command-surface.md#free-the-browsing-semantic-index)）。三個地方：

- **Settings › AI**：大小大於 0 時，語意搜尋那一列下面有一行「這台電腦上的語意搜尋索引：{size}。」和「查看…」，語意搜尋開著或關著都有（使用者 2026-12-19：換了模型之後，不知道舊模型的索引有沒有刪掉，也沒有按鈕可以刪）。「查看…」打開清單，每列一份索引：模型名稱（看不出是哪個模型時寫「PathKeep 認不出的模型」；更舊的 PathKeep 在 `sidecars/semantic-index` 留下的檔案合成一列「舊版 PathKeep 留下的索引檔」，一律「沒有在用」）和大小；下面一行是服務（內建模型、設定裡的服務名稱，或「已經從設定裡移除的服務」）· 種類（網頁／PathKeep 0.5 留下的／Agent 對話）· 網頁數或段落數 · 現在的用途：「語意搜尋正在用」（語意搜尋關著時是「打開語意搜尋時會用它」）、「正在建立」、「建立到一半，已暫停」、「排隊等著建立」、「建立到一半」、「下次建立時從這裡複製，不用重新讀每個網頁」、「沒有在用」。網頁的索引排在前面，再依用途和大小排；沒有任何檔案、也沒有建立工作的空資料夾不列（沒有東西可刪、可停）。Agent 對話的索引在它的語意搜尋開著時不能勾，說明要先到「設定 › Agent 對話」關掉。勾選之後，清單下面列出刪除會改變什麼：正在建立的停下（要重新建立，按「建立索引」）；正在從 0.5 版複製的停下（要建完，按「繼續」，剩下的網頁會重新讀取）；語意搜尋改用正在建立的那份已經建好的部分，或在重新建立之前沒有索引可用；下次建立要重新讀每個網頁，不能從 0.5 版複製；Agent 對話的索引在打開它的語意搜尋時重新建立。按鈕「刪除 {size}」，成功時通知「已刪除 {count} 個索引，釋放了 {size}」，清單關掉。讀取清單之後索引有變（`preview-expired`）時什麼都不刪：清掉勾選、重讀清單，寫「讀取清單之後索引有了變化。這是它們現在的樣子，請再選一次。」任何失敗之後都重讀大小和清單，因為同時勾了瀏覽紀錄和 Agent 對話的索引時，可能已經刪掉一部分。`archive-busy` 寫「有備份或其他存檔工作正在進行。等它結束再試。」這一行和清單在 `semantic-indexes.tsx`；Agent 對話自己的「釋放…」照舊在「設定 › Agent 對話」（`kept-index.tsx`）。
- **Settings › 儲存 › 釋放空間**：多一列「語意搜尋索引」和它的大小，跟快照一樣預設不勾。語意搜尋開著時，大小取自 AI 狀態，這一列不能勾，說明「先到「設定 › AI」關掉語意搜尋。」；關著時，打開對話框就讀一次預覽，大小和確認時用的都是這一份，讀不到時這一列不能勾，說明照拒絕原因寫（`semantic-index-free.ts`）。大小是 0 時沒有這一列。勾了索引再按刪除，**先釋放索引，再刪其他勾選的項目**：刪除會把這次執行記進存檔，存檔一變，打開時讀的預覽就過期，所以反過來的順序每次都會被拒絕。索引被拒絕時什麼都還沒刪，寫「沒有刪除任何內容：語意搜尋索引無法釋放。」加上拒絕說明；索引有變時重讀大小，寫「沒有刪除任何內容：讀取大小之後語意搜尋索引有了變化。清單上是它現在的大小，再刪除一次就會釋放。」索引已釋放、其他項目刪除失敗時寫「語意搜尋索引已釋放（{size}），但其他項目都沒有刪除。」並附原因，索引那一列消失。成功的通知「已釋放 {size}。」是兩部分的合計。
- **換模型或服務**（模型選單、新增嵌入服務、改服務的模型都走同一份說明 `SwitchConsequences`；移除目前用的嵌入服務會換回內建模型，走移除的確認）：確認內容本來就說新模型要有自己的索引、按「建立索引」才開始、建好之前語意搜尋繼續用哪個、建好之後刪掉舊的。有索引在磁碟上（大小大於 0）時多一行大小：語意搜尋關著時寫「語意搜尋關著，所以不會建立新索引，現在的索引會留在這台電腦上：{size}。要拿回這些空間，可以在「設定 › AI」的「查看…」裡刪除它，或用「設定 › 儲存」裡的「釋放空間」。」；開著、要建新索引而現在有完整索引時寫「建立期間，兩份索引都在這台電腦上；現在這份佔用 {size}。」（排在「完成之前，語意搜尋繼續用 {model}。」與「新索引完成後，用 {old} 建立的索引會被刪除。」之間）；開著的其他情況（還沒有完整索引、換回一個已經完整的索引、移除服務）寫「這台電腦上的索引現在佔用 {size}。」語意搜尋關著時移除服務不再說索引「會被刪除」：沒有索引工作會開始，所以它留著，換成上面那一行。沒有索引時不加這一行；確認視窗本身照舊出現（它還說服務會收到什麼、內建模型要下載多少）。取消保留原本的選擇；換模型或服務本身的行為不變。

2026-11-14 已修復「644 / 94」的進度與續跑範圍，設計及驗證見 [第一輪方案](../architecture/research/2026-11-semantic-progress-round1.md)。畫面區分準備、讀取來源、核對造訪、搜尋詞、建立搜尋資料與發布；比例與速度只表示當前固定範圍的核對進度。新增／更新數量獨立計算，暫停繼續不加入較晚的造訪。這不是完整資料庫的內容快照。

來源映射等獨立發現列 [後續複核](../architecture/research/2026-11-semantic-progress-audit.md)，不將它們寫成本輪已解決事項。

**作為**用戶，**我想要**用自然語言搜尋我的歷史紀錄，**以便**能找到「我記得看過某個講 local-first 的文章但記不得具體名字」這類模糊記憶。

### 需求要點

- semantic / hybrid search 已交付（W-AI-4/5/6），但 **off by default + consent-gated**（master `ai.enabled` + `semantic_index_enabled`）；沒開時 History 搜尋維持全文 / regex（lexical recall v2）。
- 模型讀不出一頁的任何詞時，這次建置會把它算進略過的頁面，繼續處理後面的頁面。該頁仍可用關鍵字搜尋。
- 向量相似度走 in-app（model2vec static 模型）或 external（OpenAI-compatible `/v1/embeddings`）embedding（Settings → AI 的「模型」選 in-app，或使用者加的 OpenAI 相容 embeddings 服務：Ollama、LM Studio、OpenAI 或相容的位址，存在 `ai.embeddingProviders`，加了就讀模型清單檢查），寫進 `derived/semantic-index/` 的分段（存檔加密時用存檔的金鑰加密），不連結 LanceDB。一頁的文字一個向量，文字相同的頁面共用；造訪不在索引裡，搜尋時從存檔讀每頁最新一次看得到的造訪，日期、設定檔、瀏覽器篩選也在存檔核對。搜尋時每個向量都計分，不逐筆、不逐頁回查資料庫。第一次建索引途中，搜尋用已經發布的部分；重建時用原本完整的索引，建完那一刻才換。細節見 [semantic-index-control.md](../architecture/semantic-index-control.md)。
- 舊工作沒有記錄模型時，啟動一律取消（包含尚未執行、游標為 0 的工作），保留索引檔案；新的增量請求才可補缺。
- 內建模型只在 AI 與語意搜尋都開啟、且選用內建 embedding 模型時下載。後端成功儲存設定後，若其中一個開關已關閉，或已改用其他服務，就取消該存檔正在進行的下載。這與按「取消下載」共用同一筆 `transferId` 與暫存檔清理。收到 `cancelled` 時收起進度；只有 `error` 才顯示失敗訊息。變更備份排程等其他設定不會中斷下載。已驗證的模型保留，重新啟用後可離線使用。「刪除所有資料」也會停止下載並清除模型。
- 設定頁與 onboarding 共用同一筆下載。每次新下載取得遞增的 `seq`，同一筆的事件沿用這個值；畫面據此辨認晚到的舊事件。連線上限是 15 秒，等待回應標頭或每次讀取內容的上限是 30 秒。只要持續收到資料，檔案可下載超過 30 秒。先訂閱 `pathkeep://model-download-progress` 再呼叫 `download_static_embedding_model`，保留回覆前收到的事件，取得 `transferId` 後只處理符合的事件。收到 `done` 後，以該筆 `transferId` 和 `providerId: "static-in-app"` 要求增量建置。後端核對已儲存的選擇；改選外部服務就拒絕，重複的完成通知則取得原來的工作 ID。切換服務本身不會觸發建置或傳送頁面文字。
- 設定頁的下載狀態（`src/lib/ipc/model-download.ts`）：一個視窗只顯示它跟著的那一筆下載。自己開始的跟回覆的 `transferId`；別的視窗（或 dev bridge 的瀏覽器）開始的，畫面打開時先訂閱事件、再用 `get_model_download_state` 問後端正在跑哪一筆，馬上顯示它目前的位元組（回應卡住時下載不會發事件，不問就只能顯示「還沒下載」），之後跟它的事件；查詢期間已收到那筆的結束事件，就不採用晚到的回覆，查詢期間收到的事件和回覆合併時每個檔案取較大的位元組數。哪一筆比較新只看 `seq`（後端每開始一筆就給更大的號碼，每個事件和查詢回覆都帶著）：`seq` 比正在跟的那筆小的事件，不論是哪一種（舊的那筆拿到回應後才發的 `fileStarted` 也一樣），都不會取代它；比較大的就換成跟它。什麼都沒跟時，只採用不比已聽過的任何一筆舊的下載。自己開始的那筆從開始的回覆就知道 `seq`。後端重新啟動後 `seq` 從 1 重新算；桌面 app 的視窗跟著重開，留著沒重新載入的 dev bridge 瀏覽器頁面會忽略新的下載，要重新載入。取消被後端接受、或存下不再要內建模型的設定（關掉語意搜尋、改選服務）之後，到那筆下載的結束事件之前，文字改成「正在停止下載…」，取消按鈕停用：這段時間後端要等手上那次讀取回來才看得到取消。跟上新的一筆之後，舊的那筆遲到的事件（包括 `cancelled`）不再動進度條，但開始它的那次設定仍會收到它自己的結束。一次嘗試在三種情況下結束：它自己的結束事件；開始被拒（沒有 transfer，也就不會有結束事件：重新讀已儲存的設定，不再要內建模型就當成取消，否則顯示失敗）；兩分鐘沒有任何事件（`waiting` 也算有動靜），這時顯示「兩分鐘沒有任何動靜」與重試，之後才到的開始回覆不會讓畫面回到下載中。已經有 `transferId` 的那筆在這之後仍然繼續聽：連線恢復就再顯示進度；之後收到 `done` 就接受，清掉「沒有動靜」，用它的 `transferId` 要求建置並重新讀設定；收到 `error` 或 `cancelled` 就照樣顯示。後端的讀取逾時讓卡住的連線在大約 30 秒沒動靜後以 `error` 結束，兩分鐘的計時只是最後的保險。別的視窗開始、這個視窗只是跟著看的那筆，兩分鐘沒動靜就不再顯示。`waiting` 時進度條維持原樣，文字說在等什麼：另一項存檔工作（匯出、還原、移動匯入）佔著存檔，或上一次下載還沒停。還不知道大小時是不確定進度條。建置被後端拒絕時同樣重新讀已儲存的設定，是使用者自己改掉的就不顯示錯誤。
- 另一個視窗可能已經改了設定，這個視窗手上的是舊的：語意搜尋的開關、取消、改選模型都改「目前存著的設定」（存之前先讀一次，用它當合併的基準），所以一個以為語意搜尋還關著的視窗按取消，照樣會把它關掉。開語意搜尋、內建模型的「下載」與「再試一次」只做畫面上那個模型：存之前讀到的（或存完回覆的）選擇是別的模型時，什麼都不存、不下載、不建置，重新讀設定讓畫面顯示目前的選擇，並用通知說另一個視窗選了哪個模型、什麼都沒傳給它。服務的建置請求帶上 `providerId`，後端選擇不同就拒絕；建立服務的索引只能從那個服務自己的動作開始，內建模型的按鈕不會。
- 內建 embedding 引擎按模型目錄在程序內共用，搜尋、漂移檢查與建置使用同一份載入的權重；目錄、驗證標記或模型檔案變更才重新驗證／載入。
- Embedding 只處理改過的頁面：存檔和 Intelligence 在同一個交易裡記下每頁最後一次改動的序號，更新只讀序號比上次大的頁面；兩邊都沒有新序號時，備份後不排更新。索引已經有向量的文字不再送出。
- 送去 embedding 的是頁面本身的文字（2026-10-15 起）：標題、「網站 · 網址路徑裡的字詞」、和標題不同的可讀標題與摘要、正文（約 512 token）；不帶 profile、造訪時間、完整網址與欄位標籤。正文抽取略過 `script` / `style` / `noscript` / `template` / `svg`。查詢與文件依模型家族加上模型要的前綴（Qwen3-Embedding、EmbeddingGemma、nomic-embed-text、E5、mxbai-embed-large；只看模型 ID），每個查詢只加一次。細節見 [embedding-text.md](../architecture/embedding-text.md)。
- 每次索引回填頁面之後，也會讀目前 Insights build 提供的 keyword search events，把每種不同的 `normalized_query` 嵌入一次。Insights 重建前可能仍有剛撤銷的搜尋，所以同時核對原始造訪仍可見，已撤銷的搜尋不會送出。送出的就是該字串，不加文件模板、位置或指令；同一個搜尋不因引擎或結果頁不同而重送。搜尋結果頁原本就會以頁面文件嵌入（標題可能含搜尋詞），現在另外保留搜尋自己的向量。還沒建 Insights 時沒有搜尋可填，下次索引更新會補；沒有向量的搜尋不會從報告裡消失。Insights 有了新的搜尋才會再讀一次全部搜尋；它在備份結束、索引更新排好之後才算，所以這次備份帶進來的新搜尋，要到下一次備份後的索引更新才有向量。
- 搜尋的向量跟頁面的向量放在同一份索引的分段裡，文字格式記為 `normalized-query-v1`。清除、重建或淘汰頁面索引時一起處理。
- 用舊版頁面文字建的索引（索引記的文字格式不是目前的）照常搜尋、照常在備份後更新，改過的頁面用目前的文字格式讀；狀態是 `stale`（`textFormat`）：Settings → AI 說明並提供「重建索引」（未完成的索引提供「從頭重來」），History 的語意提示說它是舊版文字建的。只有重建會換掉文字格式。
- 索引按「服務 ID + 模型」分開。選的索引在 `ai_index_ledger` 記它完整（`state = ready`、版本 `semantic-pages-v1`）時提供搜尋；尚未完成時，讀完成時間最近、服務仍在設定裡的完整索引，用該服務目前的位址與金鑰、該索引的模型。沒有完整索引才讀所選模型的部分索引或空索引，沿用既有的降級提示。History、Ask 的搜尋工具、程式沙箱與 MCP 都遵守同一規則；只有實際讀到上一個模型的語意平面時帶 `previousModel` 提示；空查詢、日期排序、空索引與設定漂移後的全文退路不帶。
- 換模型不啟動工作。建立、繼續與第一次填補都用增量：空索引從第一頁讀起，每讀 65,536 個網址就發布一段，搜尋用已發布的部分。暫停、取消或服務失敗時，先發布已經讀完的頁再停，下一次從那裡接著讀；app 被關掉或當機時，服務已經回答的向量留在索引旁，下一次建置不再送一次（app 內建的模型重算比讀回快，不留）。只有明確的「重建搜尋索引」（與舊版文字索引的「重建索引」）把每個向量重做：重建寫進同一個資料夾裡的 `building`，原本完整的索引照常提供搜尋、相關頁面、主題與搜尋分組，Settings → AI 在進度下方說搜尋還在用現有的索引與其頁數；建完才換上。重建被取消時，它寫的東西馬上刪掉，原本的索引不變，之後的更新也不會接著做。重建期間磁碟要放兩份索引，和換模型一樣。工作開始時保留所選索引與正在服務的索引，刪掉其餘模型的索引與完成紀錄；所選模型的索引完整之後，其餘模型的也刪掉。清理舊索引失敗寫進工作摘要並記錄日誌，不影響建置結果或所選索引，下次工作再試。
- 存檔被換掉（還原安全副本、匯入搬家檔，變動序號換了一套）之後，舊的索引不再提供搜尋，下一次建置把每頁讀一遍、沿用文字還在的向量，完成後換上；「每次備份後更新索引」開著時，換上之後馬上排這次建置，不等下一次備份。升級自 v0.5 時，第一次建置照文字把 v0.5 索引的向量搬過來，不再送去計算，搬完刪掉舊檔；「每次備份後更新索引」開著時，打開存檔就開始搬；關著時要按「建立索引」才搬，設定在那之前說這一版用不同的方式存語意索引、按了會把舊索引搬過來，舊索引已經有的文字不會再送去嵌入服務（見 [取捨文件 §9](../architecture/semantic-index-incremental-tradeoff.md)，用戶選甲）。v0.5 用舊版頁面文字建的索引搬不動，當作還沒有索引：設定說建立會讀幾個頁面，打開存檔和備份都不會自己開始建。為 PathKeep 0.5.0 準備存檔時刪掉這一版的索引，0.5.0 在下次備份後自己重建。
- 換模型前先說後果（用戶 2026-10-16：換 embedding 模型都要有明確的警告）。Settings → AI 的模型選單換模型要先在確認對話框按「換模型」，取消就什麼都不變；新增嵌入服務、或改所選服務的模型時，存檔前在對話框裡列出同樣的內容（`model-switch.tsx`）：新模型要建自己的索引（幾個頁面，按「建立索引」才開始；語意搜尋關著時，開啟後才建）；建完之前搜尋繼續用哪個索引；建完後舊模型的索引會刪掉，換回去要重建；所選模型還沒建完的索引不保留，下次建立或更新索引時刪掉；外部服務之後每次語意搜尋都要經過它，它沒開或連不上時語意搜尋不能用，不會退回別的模型，關鍵字搜尋照常；線上服務會收到頁面文字與搜尋；內建模型是靜態嵌入模型、還沒下載時要先下載多大。「建立索引」按鈕旁再說一次舊索引會刪。移除有索引的服務時，對話框說它的索引會作廢、語意搜尋改回內建靜態模型且要先建索引。
- Settings → AI 與背景工作每秒讀 `semanticIndex`：所選與服務中的索引、是否完整，以及工作狀態、暫停來源、原因、這個階段已讀與要讀的頁面數、服務做了幾個向量。讀取只查完成紀錄與有效建置工作（不含清除，優先顯示執行中的），不掃造訪或索引檔案；還有 v0.5 的索引時，多讀它檔案的標頭，看搬不搬得動。
- day-one recall mode 明確區分 `keyword`、`semantic`、`hybrid`；semantic / hybrid 必須顯示目前使用的 provider / model / index state，語義檢索不可用時要明講退化成 keyword recall。
- semantic result 以 canonical visit evidence 為核心：至少回傳 `historyId`、profile / browser、URL / title、visited time、match reason、score band，並能 deep-link 回 Explorer 查原始記錄。
- semantic index state 至少要能誠實區分 `disabled`、`blocked`、`empty`、`queued`、`paused`、`rebuilding`、`stale`、`ready`、`degraded`。`stale` 代表 archive visibility / import watermark 或 approved enrichment 已改變，使用者必須明確 rebuild，而不是假裝 index 仍是最新；`textFormat` 代表索引是用舊版頁面文字建的，只有重建能更新。`degraded`（向量缺失）是完整的索引有頁面卻沒有向量：服務對這些頁面的文字什麼都沒回。清除之後、或存檔還沒有任何造訪時建好的索引沒有向量，是 `empty`，Settings 說還沒有建立任何索引，不叫使用者重建。
- 搜尋必須覆蓋全部可用的向量與詞彙匹配頁面；日期、profile 與星號篩選不能先套在有限候選池上。結果以游標接續，頁面大小不限制總覆蓋；若索引缺失、過期或失敗，PathKeep 誠實退回 lexical recall。semantic metadata / queue 固定落在 `derived/intelligence.db`、向量落在 `derived/semantic-index/`、assistant chat / agent trace 落在 `derived/agent.db`；Turso 不承擔向量 payload mirror。
- 搜尋 tuning（RRF `k`、lexical / semantic weight、starred boost）是 consent knob，入口在 Settings（W-AI-9-A），於 config load 時 clamp。

### History 詳情的相關頁面

選一頁後，詳情面板在「同一次瀏覽」之後列出最多六個相關頁面：語意索引裡跟它最像的頁，不分時間，也不受目前列表的搜尋與篩選影響。每列有網站圖示、標題、網站和多久以前看過。點一列，詳情面板換成那一頁，列表不動。

- 同一頁換了網址（翻頁、錨點、標題後面多了版塊名或未讀數）只出現一次，頁面自己不出現，已撤銷的匯入也不出現。
- 其他網站還有夠像的頁時，同一網站最多佔三列。
- 太不像的不列：分數要高於索引裡隨機兩頁相似度的第 98 百分位。一頁都沒有時寫「沒有找到相似的頁面」。
- 這頁還沒進索引時寫「這個頁面還沒有建立索引」；索引正在改寫時寫「搜尋索引正在更新」；語意搜尋關閉或服務不能用時，整段不顯示。用內建靜態模型時，標題下說明同網站的頁容易排在前面。
- 不呼叫 embedding 服務，用索引裡已有的向量掃一遍 int8 plane，不跑搜尋的造訪範圍串流。100 萬次造訪時一次約 13 ms（256 維）、28 ms（1,024 維）。超大語料的記憶體限制跟語意搜尋一樣（BACKLOG `WORK-VECTOR-MEMORY-AT-SCALE`）。規則的來由與量測見 [related pages 研究記錄](../architecture/research/2026-10-related-pages.md)。

### Search drill-in 的相似搜尋

`/browsing/insights/search/:query` 的「相似搜尋」列出最多八種其他搜尋，不受目前日期範圍限制。每列保留使用者最近一次的拼字、所有時間的搜尋次數和最後搜尋時間，點擊開啟它自己的 drill-in。頁面已列出的其他說法、搜尋自己和很短的搜尋不再列出。

這次讀取只用搜尋自己的向量，不加頁面向量，也不分組。它掃過所有已存的搜尋向量，只保留目前 Insights generation 還有、且原始造訪仍可見的 keyword searches；相似度至少要達到這批有效向量隨機兩兩比較的第 99 百分位（固定種子，20,000 對）。沒有結果、尚未索引、載入與錯誤都有各自的狀態；載入立即顯示 skeleton。語意索引不可用時整段隱藏，靜態模型附一句主要按共同字詞找相似搜尋的說明。讀取不呼叫 embedding 服務。第一次打開要走過所有搜尋事件一次（100 萬種搜尋約 1 秒），之後到 Insights 重建、archive 有新的備份 / 匯入 / 撤銷 / 還原或搜尋向量更新之前，都用記憶體裡的結果（約 50–75 ms）。不同搜尋若有一天累積到數百萬，這次掃描的記憶體限制和頁面搜尋相同，追蹤在 BACKLOG `WORK-VECTOR-MEMORY-AT-SCALE`。

---

## 2. AI 助手（Ask My History）

2026-10 Turso agent storage: transcripts and run journals use the session's
`Vault` and `derived/agent.db`. Conversation lists return `nextCursor`, so the old
200-row limit bounds one page. `list_ai_messages` provides sequence-based message
pages. Full transcript loading and atomic whole-transcript saving keep their existing
contract. The frontend must follow list cursors to expose all conversations; it must
not submit a partial message page as a complete transcript. Request/response fields
are specified in [data-model.md](../architecture/data-model.md#migration-in-progress).

**作為**用戶，**我想要**用自然語言問我的歷史紀錄問題，**以便**能在不手動翻閱的情況下回顧過去的研究。

### 需求要點

- 基於 LLM 的問答，context 來自 archive 的 agentic RAG 檢索（rig.rs 驅動）。
- 問的不是網際網路，而是「我的過去」：
  - 「我什麼時候開始研究 MCP 的？」
  - 「我上次比較 vectorDB 方案時看了哪些東西？」
  - 「我最近三個月在哪些領域花了最多時間？」
- Agentic search：LLM 可以多步檢索、比較、歸納。
- 瀏覽紀錄在「管理資料類型」裡關閉時，Ask 沒有任何讀瀏覽紀錄的工具，也拿不到存檔的日期範圍與造訪數；模型被告知它關著，需要用到時照實說。暫停時照樣能讀。
- `intelligence_report` 的 `report="topics"` 按語義分組一段期間的頁面，給模型每組的份量、代表頁標題、前三個網站與五個最多造訪的頁面。必須給 `start_date` / `end_date`（包含首尾的本地日期，沿用 Insights 的時區），最多 31 天；更長的期間要逐月問。它直接讀 Ask 搜尋所用的 serving semantic index，不要求先建 Insights，也不呼叫 embedding 服務。沒有 provider、索引為空或模型 fingerprint 已變時，明說原因並指向 `search_history` / `report="sessions"`。
- topics 中每個有可用向量的頁面只屬於一組；沒有向量或向量為零的頁面計入 `notIndexed`，總頁數與造訪數仍包含它們。`topic="t3"` 配合同樣日期讀取該組的全部頁面，按造訪數排列；每頁含最新造訪的 `historyId`、標題、網址、期間造訪數與最後造訪的本地時間（含星期）。清單與 drill-down 都可用 `output_cursor` 接續長報告。topic id 是這次視窗與索引的排序結果，索引或存檔改變後應重新讀清單。服務中的是內建靜態模型時，結果附一句 `note`：同一網站的頁面容易歸成一組，提醒模型照實說明並建議改用 contextual 模型（用戶 2026-10-17 決定主題對所有模型都提供，靜態模型加註）。
- `intelligence_report` 的 `report="searches"` 按意思分組一段期間的 keyword searches，連同 search trails 打開的頁面。必須給首尾本地日期 `start_date` / `end_date`，最多 31 天（更長逐月問），沿用 topics 的時區、星期與 `output_cursor` 輸出方式。需要已發布的 Insights build 和 Ask 搜尋使用的 serving semantic index；少了哪個就明說，並指向 `report="search_trails"`。
- 每種搜尋以自己的向量，加上其 trails 最常打開的三頁之平均向量，再正規化。頁面只取 trail member 的 `landing` / `click`，透過 `.pkpos` 讀既有頁面向量。沒有已索引的開啟頁面就用搜尋本身；查詢與頁面方向剛好完全抵消時，也保留搜尋本身。分組用 average linkage（最近鄰鏈與 Lance–Williams 更新），門檻是視窗向量隨機兩兩比較的第 98 百分位，固定種子抽 20,000 對。
- 視窗的每種 keyword search 恰好在一組，或計入 `short`、`notIndexed`、`notGrouped`。短詞指不足三個拉丁字母／數字，或一個中日韓字元。平均連結需要平方記憶體，所以最多分組 4,096 種已索引搜尋；超量時先保留 trail 較多的，同量按首次搜尋和文字排序，未分的數量、搜尋次數、原因與少量例子會回報。導覽型搜尋不在 keyword searches 的母數裡。
- 群組依涵蓋天數、trail 數、首次搜尋時間排序，id 是 `s1`、`s2`……。每組列出說法（按 trail 數、最後搜尋時間）、搜尋次數、去重的 trail 數、本地日期的天數與首尾、開啟頁面按造訪數的前三個網站與前五頁。`group="s3"` 配合同樣日期，列出該組每種說法、每次搜尋事件與全部開啟頁面；頁面含最新 trail 造訪的 `historyId`、標題、網址與造訪次數。同一 trail 可能含兩組的搜尋，所以它可在兩組各出現一次；組內不因有多種說法重複計數。靜態模型附一句分組比較依賴共同字詞的說明。這些群組不保存，也不取代 deterministic query families。
- 回答必須附帶 evidence（哪些歷史紀錄支持了這個結論）。
- 這是**顯式觸發**的功能，不是背景常駐。
- assistant response state 必須誠實可見：`queued`、`completed`、`insufficient-evidence`、`failed`、`cancelled`，並保留 `jobId` / `runId` / provider snapshot 供 audit trace 與 queue reload。
- citation contract 至少包含 `historyId`、`profileId`、URL / title、visited time、score；若 citation ranking 後沒有可保留 evidence，assistant 必須拒答，而不是補一個看似合理的答案。
- running AI / deterministic job 改為 cooperative stop request，而不是假裝立即中斷。UI 必須清楚說明「已請求取消，會在目前 phase / chunk 邊界停止」。
- Assistant 必須尊重 shell 的共享 profile scope；若使用者透過 deep-link 帶進明確 `profileId`，頁面級 scope 優先於共享 scope。
- Assistant 的 empty / AI-disabled state 不能只剩靜態說明；至少要提供 seeded prompt 建議、queue / settings 修復入口，以及在共享 profile scope 生效時明講目前回答邊界是 scoped view。
- shipped（W-AI-1/2/3/7）：Assistant 現在是 streaming chat surface——token / reasoning / tool-use 即時可視，markdown 串流渲染，引用的頁面可連回 History（`/browsing/history?q=<標題>&visit=<id>`）。底層是自己寫的 agent loop（取消、token 預算、回合上限、引用）。回答中途 app 被關掉或當掉，那則回答標成中斷，要重問；不會從中斷處續跑（用戶 2026-10-09 決定：不做續跑，改正這裡原本「崩潰可續跑不重複收費」的說法）。重開對話時讀得到的是每則回答的引用與 token 用量。Agent 可呼叫 5 個工具：`search_history`（hybrid，沒有 embedding provider 時只用關鍵字）、`run_code`（code-mode 沙箱，見 §4-code-mode）、`intelligence_report`（洞察的統計與結構報告）、`list_stars`（已加星的頁面與網站）、`list_annotations`（備註與標籤）。chat 持久化在 `derived/agent.db`，transcript **不進 export**。整個 surface gated on `ai.enabled && assistant_enabled`（預設關）。
- 2026-10-13（`WORK-ASK-2026-10`，用戶 2026-10-12 回報助理答非所問、看不到 context）：
  - **給模型的話**：每次 run 只有一則 system message，放在最前面：今天的日期、時區、存檔的範圍，然後幾條規則（用使用者最新一則訊息的語言回答；使用者把選擇交給它時自己挑一件事做、不要再問；每個標題、網址、時間、數字都要出自這段對話的工具結果；相對日期換成 start_date / end_date；工具給的時間已是本地時間；夠了就停下來回答並列出用到的頁面），最後接使用者在 Settings 寫的指示（`assistantSystemPrompt`）。之前前端送的指示是第二則 system message，很多模型的 chat template 只讀第一則。系統說明與工具說明從約 5K token 縮到約 2K（實測 qwen3.6 第一輪 2,091 token）。
  - **context**：從服務讀模型一次能讀多少（`chat_context_length`：LM Studio、Ollama 只算已載入的、Google 給輸入上限、OpenAI 與 Anthropic 不說就是不知道）。每輪留給思考與回答的空間是 context 的四分之一（1K 到 8K，不知道 context 時 4K；之前一律 1,200，Qwen3 的思考就用完了。那個 1,200 是服務設定裡一個介面上改不到的欄位 `maxTokens` 的預設值，所以每個存下來的服務都帶著它；這個欄位拿掉了，舊設定裡的值讀進來時忽略），整次 run 的 prompt 用剩下的。送出前先估：放不下就不送、回答寫明原因與修法（`contextTooSmall`）——LM Studio、Ollama 塞不下會默默把中間截掉，使用者那句常剛好在中間。估算不用 tokenizer：中日韓文字一字一 token，其餘每 4 bytes 一 token（`estimate_request_tokens`）。
  - **輸入框**：左邊選回答用的服務與模型（每個已啟用的聊天服務、它的模型、哪些已載入、各讀多少），右邊顯示下一則訊息約占模型 context 的多少（「2.9K / 32K」，不知道上限時寫「上限未知」），80% 起變色並提醒，超過時紅色並說明不會送出與修法。估算跟後端送出前的檢查是同一條規則。
  - **回答**：模型在呼叫工具前寫的話放進思考，只有最後一輪是答案。每則回答下面寫是哪個模型寫的（`agent_runs.model`）與這個回答的 token 總數（每次請求加總，重開後同一個數）。引用的頁面重開後照當下的順序（之前照 visit id，「在 History 打開」可能指到別頁）。
  - **對話**：使用者的訊息可以編輯，從那則重來，後面的回答丟掉（用戶選的）；完成的回答也能「重新回答」。對話選單可「匯出為 Markdown…」，跳系統的儲存對話框。
  - **時間與星期**（2026-10-17，`WORK-ASK-WEEKDAYS`）：工具給模型的時間一律是本地時間加星期（`2026-10-15 Thu 14:02`，搜尋結果、報告的 `*Local`、星號與備註）；報告裡每個日子（`date` / `dateKey`）下一行是 `weekday`，緊挨著日期，報告分頁時不會跟日期分開。星期用固定的英文縮寫，跟 system prompt 一樣，模型照使用者的語言說。程式沙箱的 `visitedAtLocal` 仍是 `YYYY-MM-DD HH:MM`（腳本會切這個字串），星期是另一個欄位 `localWeekday`。起因：qwen3.8-27b-splash 回答「總結一下這週」時把週四 10/15 說成週五——星期留給模型自己推就會錯。
  - **工具參數正規化**：只解開一層 JSON 字串，必須是物件，拒絕重複 key；去空白後只配對唯一 schema 欄位。純量只做簡單可驗證的轉換，required／enum 錯誤附 JSON 路徑與原始參數。取消時停止，不替未執行的工具補寫「已中斷」結果；往後的對話只帶文字歷史。
  - **工具**：參數名不認得就拒絕並列出合法的參數（之前默默丟掉：qwen3.6 經 LM Studio 偶爾把 `end_date` 寫成 `end_date2026-10-09`，結果查錯日期；現在它收到錯誤馬上改正）。cursor 用錯時的錯誤說明要怎麼改。
  - 在這台機器上用 LM Studio 的 qwen3.6-35b-a3b-splash 實測四種問題（中文開放式、使用者說「你隨便做」、英文「第一次」、中文「上週五」）：都用對的語言、沒有反問、內容出自工具結果，每題 2–18 秒。

---

## 3. 外部 AI 工具整合

**作為**用戶，**我想要**能讓外部 AI 工具存取我的瀏覽歷史，**以便**在其他 AI 助手中也能搜尋和利用我的歷史紀錄。

### MCP Server

> **shipped（W-AI-9-B）：** localhost stdio MCP server 已交付（`vault-worker/src/mcp.rs`，`mcp-server` CLI），opt-in、hard-default-OFF（`ai.enabled && mcp_enabled`，皆預設關）、unlock-gated、**read-only**（只有 `search-history` / `archive-status` / `usage-guide` 三個 tool，無任何 write/mutation tool）。SQLCipher key 留在 worker，**永遠不跨給外部 caller**；search limit clamp 到 `[1, 50]`；每次外部查詢寫一筆 `mcp_query` run 進 Audit ledger。詳細邊界見 [ai-security-posture.md](../architecture/ai-security-posture.md) §3。

- 在 Settings 的 AI provider / integration preferences 中手動開啟。
- 外部 App 讀了什麼（2026-10-13）：Settings → AI 的「其他 App 讀了什麼」列出每一筆 `mcp_query`，新的在前：哪個 tool、搜了什麼、限哪個網站、交出幾頁、整個存檔有幾頁符合（「交出 10 頁（符合 300 頁）」：App 一次只拿到一頁結果，要更多得再查一次，那是另一列；2026-10-13 之前的紀錄沒有記交出幾頁，只寫符合幾頁）。MCP 開著時一定顯示；關掉後只要有紀錄也照樣顯示，因為那是已經離開 PathKeep 的東西。紀錄可能有上千筆，清單虛擬化、捲動時每次讀 50 筆（`load_mcp_queries`，`runs(run_type, id)` 索引）。索引建置（`ai_index`）在 Background work 的工作清單看得到，不另外列；舊的 `assistant` run 見 `WORK-ASSISTANT-JOB-TYPE`。E2E：`mcp-log.spec` 用 Settings 列出的命令真的啟動 MCP server、用 stdio 呼叫 tool，再看清單。
- App 只會在 AI / MCP 明確啟用、且當前 app session 處於 unlocked 時允許本地 MCP server 回答。v0.4：PathKeep 自己不常駐 server；使用者的工具需要時用 Settings → AI 列出的命令啟動它，開關只決定准不准。
- 提供搜尋、檢索歷史紀錄的 MCP tools；若 session 之後被 App Lock 鎖住，history query 相關 tool 必須回傳 locked refusal，而不是繞過 UI 直接讀 archive。瀏覽紀錄關閉時，`search-history` 回 `kind-off`。
- 安全考量：只綁定 localhost，不對外暴露，並且必須尊重 visibility、lock state 與 capability gating。
- 若沒有 embedding provider，但使用者仍明確啟用 AI + MCP，read-only recall 仍可在 lexical mode 下運作；consent / capability copy 必須明講 semantic recall 目前不可用。
- Integrations 的 generated-artifact review 是 preview-only surface：要顯示 command、MCP JSON、skill markdown、consent summary、scope boundary 與 audit trace，供使用者手動複製；不能假裝已經自動安裝到外部工具。Settings 只保留 provider / API key / capability preferences。
- 每一次 MCP search 都必須寫入 dedicated `mcp_query` run，而不是混進 backup / assistant / generic utility run。

### AI IDE Skill

- （v0.4 沒有介面產生或顯示這個檔案。）提供一個 skill 定義檔（markdown 格式的指令文件），讓 AI coding assistant（如 Cursor, Gemini CLI, Copilot 等）能夠理解如何使用 MCP server 搜尋用戶的歷史紀錄。
- Skill 描述：可用的 MCP tools、典型查詢範例、回傳資料格式。
- 搭配 MCP server 使用 — skill 告訴 AI「怎麼問」，MCP server 負責「怎麼答」。

---

## 4. 洞察系統（Insights）

**作為**用戶，**我想要**看到基於我的長期歷史紀錄生成的洞察，**以便**理解自己的興趣演化、工作模式、和注意力走向。

### 架構原則

洞察系統採用**模塊化設計**：每個洞察功能是一個獨立的模塊，有自己的數據需求、計算邏輯和 UI 呈現。

- 新的洞察可以獨立開發和添加，不影響現有功能。
- 用戶可以選擇開啟/關閉個別洞察模塊。
- 不同模塊可以有不同的計算頻率和觸發條件。
- 第三方未來可以貢獻新的洞察插件。

每個洞察模塊定義：

- **名稱和描述**
- **數據依賴**：需要哪些表、哪些 enrichment、是否需要 embedding
- **計算邏輯**：怎麼從原始數據算出洞察結果
- **觸發條件**：什麼時候重算（每次備份後、每天、每週、手動）
- **UI 組件**：怎麼展示

### 查過的事（Things you looked into）

Insights「搜尋」的第一張摘要卡，只在目前服務中的語意索引有搜尋向量時顯示；沒有時原有搜尋區不變。用搜尋本身的文字，加上 trail 開啟頁面的向量分組，不呼叫模型。與 Ask `report="searches"` 共用分組、短詞規則、4,096 個搜尋上限與按天數／trail 數排序；Ask 的輸出契約不變。內建靜態模型會註明分組偏向共同用詞，連到 Settings → AI。

- 最多 31 天顯示前 6 組，可只看一個瀏覽器設定檔。每組列最常用的文字與另外兩種文字、搜尋次數、出現天數、開啟的不同頁面數，以及每天一格的日期帶（有搜尋的日期填品牌熱度色）。超過三種文字的組另列其餘搜尋的數量。只顯示開過頁面或在多天出現的組；過短、未索引與超額搜尋的計數仍由共用分組負責。
- 更長範圍按日曆月由新到舊，每月前 3 組，日期帶涵蓋整月。卡片說明月份邊界可能超出所選日期；即使選了一個設定檔，月份仍涵蓋所有瀏覽器，副標會說明。月份在卡內捲動，邊緣淡出提示還有內容，清單虛擬化。
- 每組連到最常用文字的 `/browsing/insights/search/:query`，保留目前範圍與設定檔；drill-in 原有的相似搜尋可繼續找。ⓘ 說明資料邊界、日期、搜尋筆數與計算時間，有助理服務時提供「問問助理」。
- 立即顯示列 skeleton；錯誤只影響本卡並可重試。未完成的月份是「更新中…」，每 5 秒重讀，不當成沒有資料。沒有可顯示的組時，明說只計哪些關鍵字搜尋。

7／30 天到今天、所有瀏覽器，以及每個日曆月的分組，存入既有 `intelligence_overview_snapshots`（`band=all`，`scope_key=search-groups:d7`／`search-groups:d30`／`search-groups:YYYY-MM`），不改 archive schema。索引 pass 填完搜尋向量後，以及每次 Insights 建置後，各跑一次獨立背景步驟；模型切換的完整重建在向量齊全後一次處理全部月份。啟動既有索引或跨過午夜後第一次讀到過期列，也會排同一步驟，避免一直停在更新中。其他最多 31 天的範圍在命令 worker 上分組。

失效分兩層：便宜簽章包含服務中的 navigation generations、搜尋規則簽章、該窗搜尋事件與 trail 成員的數量／最高 visit id、語意索引的發布（每次發布都換）與它的向量、搜尋向量數量、時區、規則版本及 archive 變更簽章（讓尚未重建的 undo 也失效）。簽章沒變不讀分組輸入；變了才 digest 實際搜尋事件、文字／次數／日期／trail、可見 trail 頁面及其向量 content key／是否存在，再加索引的 lineage（重建或換模型才換）、時區與分組規則版本。digest 相同保留分組：只改了別的頁面的更新雖然重新發布，不迫使 linkage 重跑。事件直接串流雜湊，不為指紋保留所有事件。寫入時在 Intelligence writer 上重驗簽章，拒絕跨世代結果；背景 warmers 串行，讀取不等它們。只存文字、計數、日期和前幾個頁面的 visit id，不存標題。

### 分析管線

```
層 1：結構特徵提取
  從每條歷史紀錄中提取可計算的特徵：
  URL 結構、domain / page 類型、搜尋關鍵詞、transition/referrer、
  訪問時間/星期/時段、訪問頻率、reopen / revisit evidence tier

層 2：Burst / Query Group / Thread 構建
  把零散的頁面訪問聚合成有意義的單元：
  相鄰訪問 → burst → query group → cross-burst / cross-day thread merge → 偵測 reopen

層 3：Topic 聚類和時間序列
  deterministic topic / refind-page / 搜尋落地網站 signals →
  optional embeddings 只作 additive coverage，而不是 baseline truth

層 4：LLM 增強
  為 topic 和 thread 起人類可讀的名字 →
  生成對比式摘要 → 解釋為什麼某個洞察值得關注
```

### V1 洞察功能

##### 🕐 歷史上的今天（On This Day）

讓用戶看到過去幾年的同一天，自己在瀏覽什麼。

- 拉出歷年同一天（±1 天容差）的歷史紀錄，按年份分組展示。
- 同一天的比對以洞察時區的日曆日為準（`docs/architecture/insights-time-zone.md`），不用 raw UTC 日期切片假裝對齊「今天」。
- 當前年份今天的紀錄不屬於 `On This Day`；這張卡只用來回看過去幾年的同一天，不能把今天剛產生的瀏覽紀錄混進歷史回顧。
- 如果有足夠數據，用 LLM 生成一句話摘要。
- 這張卡現在是 **Dashboard-only** surface，不再放進 `/intelligence`；因為它不受 Intelligence route time scope 影響，留在 Dashboard 更誠實。
- **實現**：純數據庫查詢，不需要 embedding。有 LLM 時可生成摘要，沒有也能用。

##### 📊 定期總結（Periodic Summaries）

自動生成日度、週度、月度、年度的瀏覽總結。

- **日度總結**：今天你主要在研究什麼？訪問了多少個頁面？最活躍的 domain 是什麼？
- **週度總結**：和上週相比，你的研究重心有什麼變化？本週新出現了什麼主題？
- **月度總結**：本月的主題分布、最深入的研究線、最常用的資訊來源。
- **年度總結**：年度回顧 — 你這一年的注意力分布、主要的研究階段和轉折點。
- **實現**：統計部分不需要 AI。2026-04-12 起，backend deterministic registry 必須至少輸出 backend-owned periodic summary 與 adjacent-window contrastive summary，讓 AI disabled 時仍可顯示 summary card；LLM 只負責之後把這些結構化差異改寫成人話。

##### 🌊 Topic Timeline（主題時間軸）

你最近在關注什麼？哪些主題在升溫？哪些在冷卻？

- 以視覺化的方式展示主題隨時間的變化。
- 用戶可以點擊任何一個主題，看到具體頁面和時間分布。
- **2026-04-13 truth note:** 現在 shipping 的 topic timeline 已不是這段最早寫下的 embedding-first 方案。當前實作是 deterministic aggregation：先由 burst / query group / thread 建立研究線，再用 thread / query-group title 的 token similarity 收斂 topic label，UI 目前呈現的是 lightweight topic overview，不是完整 semantic topic workspace。embedding 與 LLM naming 只保留為 optional / future additive layer。

##### 🧵 Task / Thread Detection（任務和研究線偵測）

自動把歷史紀錄切成一個個有意義的任務。

- 自動偵測進行中的研究線：跨天持續的、語義上連貫的一系列訪問。
- 偵測「任務重新打開」：停了幾天又回來繼續的研究線。
- **實現**：M5 之後以 burst / query group / reference-page reuse / reopen evidence 為 baseline；embedding merge 只作 optional additive layer。

##### 🔄 Open Loops（未完成的任務）

找出反覆在看但一直沒完成的事情。

- **實現**：基於 thread 的 revisit 次數和是否出現收斂信號。

##### 💎 Important but Unsaved（重要但沒保存的頁面）

你看了很多次、顯然覺得重要，但從來沒有 bookmark 的頁面。

- **實現**：importance 以 revisit、reference-page reuse、query-group 後段穩定落點與 deterministic centrality signal 為主；不再依賴 estimated dwell。
- **2026-04-12 truth note:** 這張卡仍 deferred。當前 canonical archive 尚未 ingest bookmark / saved-page facts，所以 backend 不得假裝已能判定「沒保存」；在 bookmark source 落地前，只允許保留為 source-doc deferred item，不得在 UI 冒充 shipping surface。

##### 📈 Explore vs Exploit（探索 vs 深挖）

你最近是在到處看新東西，還是在集中鑽研某個問題？

- **實現**：計算 domain Shannon entropy、新 domain 佔比、revisit concentration。

##### 🗺️ Source Role Map（資訊來源角色圖）

根據實際使用方式，把常用網站分成角色：搜尋入口、社群探索、問題定位、學習消費等。

##### 🔍 Query Reformulation Ladder（搜尋問題的演化路徑）

分析同一研究線中搜尋關鍵詞的演化方向。目前只有 Chromium 系瀏覽器能提供這個數據。

##### 🌐 Site Analytics（網站統計）

按 domain 統計訪問次數、revisit / reopen evidence 與 source role。純數據庫查詢和統計計算，不需要 AI。

##### 🎯 Contrastive Summary（對比式摘要）

「這週 vs 上週，你的研究重心變了什麼？」把結構化差異交給 LLM 寫成人話。

- **2026-04-12 implementation note:** deterministic backend 現在必須先輸出 adjacent-window contrast summary，再讓 optional LLM 在此之上改寫；沒有 AI provider 時，Insights 仍要顯示 deterministic contrast card，而不是整塊 summary 變空。

### V1 洞察顯示契約

- 每張 insight card 都必須顯示生成時間、資料視窗、evidence 數量，以及是否依賴 Chromium-only enhancement。（v0.4：每張卡的 ⓘ 寫出計算時間、範圍、狀態、算法，以及這張卡依據多少資料：它在這個範圍與設定檔裡看過的全部資料，不是它列出來的那幾列；用它自己數的東西當單位〔section meta 的 `evidence`：`count` 與 `unit`〕。看同一批資料的卡寫同一個數。熱門網站是網站造訪、不含搜尋；常搜尋、在哪裡搜尋、搜尋什麼是搜尋；搜尋得怎麼樣、試了好幾次的搜尋、比較過的頁面是搜尋與之後打開的頁面〔範圍內開始的 search trail〕；搜尋最後到了哪裡只看有打開網站的搜尋；新網站、習慣是有瀏覽的天數；探索還是專注、各瀏覽器對比是網站造訪；在網站之間怎麼走是範圍內開始的瀏覽 session〔它按天讀 session 的片段，前一晚跨進範圍第一天的那段是唯一的差別〕；常重開的頁面、你回頭再看的事、哪類網站、節奏、day 是全部造訪。單位在 `intelligence_sections.rs` 的登記表；數法在 `fill_sections_evidence`，跟兩批讀取一起算、存進快照〔全部時間與到今天為止的範圍打開時不再數〕，每個範圍與單位只數一次，讀日 rollup、站-日快取或 trail / session 的範圍索引，不掃造訪表。沒有單一單位的卡〔摘要、這一天、drill-in〕不寫；site、search、page drill-in 的 KPI 已經是它自己的數；只用 Chromium 才記錄的資料的卡加註〔`chromiumOnly`〕。有 AI 服務時 ⓘ 裡有「問問助理」：在 Ask 開新對話，輸入框放好這張卡的問題與日期，使用者送出才送。）
- Dashboard 的 On This Day，以及 Intelligence 的 Site Analytics / Periodic Summary / Topic Timeline，都必須能 deep-link 回 Explorer evidence，或帶著 scoped question 跳進 Assistant。
- deterministic intelligence baseline 也屬於正式 shipping surface：`open-loop` / `revisit` cards 與 `query ladders` 必須在沒有 embedding / LLM 時仍可用；`query ladders` 只在 Chromium search term evidence 形成至少 2-step refinement 時顯示，並能 deep-link 回 Explorer 的 canonical query。
- 即使 AI disabled、provider unavailable、embedding 尚未建立，或 AI-generated card / topic surface 暫時為空，On This Day（Dashboard）、Site Analytics、Periodic Summary 這類 canonical / statistical surface 仍必須用純資料庫 / 統計結果繼續顯示，而不是讓整個 intelligence 區塊變空白。
- explainability panel 必須可列出該 insight 使用的 evidence 與補充 notes，不能只顯示一段摘要。
- 切換共享 profile scope、重新整理 insights，或 explain request 失敗時，Insights 必須先清空上一個 scope / 上一次 explain 的 cards、selected insight、explanation 與相關 error，再等待新的結果；不能把舊 evidence 殘留在新的 scoped view。
- zero-data、新 archive、AI disabled、index rebuilding、provider unavailable 等情境都必須回傳 honest fallback，而不是合成看似完整的 insight。
- ~~Insights page 必須顯示目前是否套用了共享 profile scope~~：2026-10-08 起 Insights 有自己的設定檔篩選，頁首的「瀏覽器設定檔」顯示選了哪個，每張卡與 drill-in 都按它重算（`insights.spec`「a custom range and one browser profile count only their visits」）。

### M4-A 進階 intelligence slice

- （v0.4：storage analytics 在 Settings → Storage，不在 Insights。）Insights 頁現在還必須顯示 storage analytics：tracked storage、reclaimable bytes、dominant group，以及 latest growth signal。這個 growth signal 必須能 deep-link 回對應的 Audit run，而不是只停在摘要數字。
- storage analytics 的 top-level summary 現在固定先分成兩個 bucket：`core history`（canonical archive + source evidence）與 `other data`（search / intelligence projection、semantic index、content blobs、audit artifacts、exports、temporary files）。更細的 breakdown 再在卡片內展開，而不是先讓使用者背四個內部 slice 名稱。
- Maintenance 頁必須提供 enrichment / derived-state panel，顯示 built-in plugin registry、network boundary、freshness、derived tables、storage impact、enable / disable control，以及 rebuild / clear controls。runtime queue / recent job review 不在 Maintenance 內複製，必須 deep-link 到 Jobs。plugin / module 的內部版本標記屬 diagnostics / runtime trace，不應佔據主產品 review chrome。
- shell chrome 左下角必須常駐一個小型 background-work status strip，顯示 queued / running / failed 概況並 deep-link 到 dedicated Jobs 頁；使用者不應該只能靠 Settings / Intelligence 才知道 background queue 還在跑什麼。
- `/intelligence` route entry 不得再一次 fan-out 二十多條 foreground IPC request。accepted shipping contract 是 route-level staged overview：先批次載入 runtime digest、digest summary、首屏可見卡片與其 section metadata，再在 first paint / idle 後補 secondary grid 與較低優先 detail。
- Insights 的範圍：全部時間（預設）/ 1 年 / 90 天 / 30 天 / 7 天 / 自訂，另可只看一個瀏覽器設定檔。舊 `/intelligence` 的 `Day / Week / Month / Quarter / Year` 已不存在。首次進入一直是全部時間（2026-06-20 起，見 intelligence-all-time-cache-invalidation.md）；2026-10 redesign 一度改成 30 天並拿掉全部時間，2026-10-08 依用戶要求恢復。全部時間用 `?range=all` 深連結，不用 custom `start/end` 偽裝；送給後端的仍是具體的 `DateRange`。全部時間（所有設定檔與單一設定檔）和到今天為止的 1 年 / 90 天 / 30 天 / 7 天（所有設定檔）的兩批，都由每次建置後暖好的快照回答（`warm_overview_snapshots`），所以範圍切換在任何大小的 archive 上都馬上有數字；最近的範圍每天往前移，快照的指紋含它的日期，app 在新的一天打開時，背景先把它們算好（`warm_recent_overviews_if_stale`）。自訂範圍與單一設定檔的最近範圍每次現算。快照的失效策略見 [intelligence-all-time-cache-invalidation.md](../plan/intelligence-all-time-cache-invalidation.md)。
- secondary grid 不能再被單一 all-or-nothing ready flag 鎖住。若某張 secondary card 的 overview cache 或 section cache 已經 warm，它應該先獨立 render；尚未有 cache 的卡片保留 skeleton。cold path 仍以 secondary overview batch 為主，不能退回多個 foreground IPC fan-out。
- sidebar、Dashboard 與 `/intelligence` 的 runtime digest 必須共享同一份 shell-level runtime polling source；不能讓 `loadAiQueueStatus` / `loadIntelligenceRuntime` 因多個 route/surface 同時掛載而被重複輪詢。
- long-running derived-data job 不能只顯示抽象的 `running`。deterministic rebuild 至少要持續更新 phase、heartbeat 與 coarse progress（例如目前在哪個 phase、已處理幾筆 / 總筆數），讓 Jobs 頁和 shell footer 都能分辨「仍在前進」與「疑似卡死」。
- 背景任務把 `content-fetch` 合成一項「網頁摘要」。選取下一批網頁、等候網站或網路連線時仍算執行中。等候時顯示下次嘗試時間。使用者暫停佇列時才列在等待中。剩餘頁數歸零後，今天處理過的網頁合併列在今天完成，時間取最後一頁的完成時間。
- 「網頁摘要」分開計算有摘要與沒有摘要的頁數。任務列顯示今天的數字，設定狀態讀取整個存檔的結果。無法讀取的單頁不進「需要你看一下」。
- built-in enrichment registry：`title-normalization`（local-only，目前不會執行，見下一條）+ network-backed content-fetch（W-ENRICH，site adapters + og:image）。content-fetch 的 master switch `content_fetch_enabled` **預設 OFF**：開啟前沒有任何網路 egress；它和只管離線 title plugin 的 `enrichment_enabled` 是兩個獨立 flag。
- `title-normalization` 目前不會執行。它的用途是把 noisy browser title、redirect suffix 與 URL fallback 收斂成更穩定的 evidence label；設定裡預設為啟用，但正式程式沒有任何地方建立它的 job（`enqueue_enrichment_job` 只在測試中編譯，見 `intelligence_runtime/enqueue.rs`），所以它從不產生結果。Deterministic insights 不需要它也能用。
- content-fetch（W-ENRICH）已交付：site adapters（如 YouTube / Vimeo metadata）+ og:image 預覽抓取，正文 blob 存 `sidecars/intelligence-blobs/`（content-addressed，不進 export），capped `enrichment_summary` 進 intelligence DB 供離線搜尋。egress hard-default-OFF、triple consent gate（master + per-extractor + per-domain）、SSRF-guarded、無 cookie/Referer、per-host rate-limited（見 [ai-security-posture.md](../architecture/ai-security-posture.md) §4）。
- built-in enrichment runtime 目前仍是 first-party only：Maintenance / Jobs / Intelligence 可以 review 內建 runtime state，retry / cancel 的 canonical runtime queue surface 是 Jobs；third-party plugin execution 仍 deferred，直到獨立 sandbox / permission ADR 存在。
- queue / runtime contract 以 durable lease + heartbeat + cooperative stop 為準：claim 必須 compare-and-set，running cancel 只會設 stop request，worker 需在 phase / chunk 邊界自行結束並留下 cancelled trace；terminal success 不得覆蓋已 cancel / failed 的 job。
- derived intelligence refresh 在 backup / import 成功後必須自動排入 runtime job 並留下可 review 的 queue / recent-job trace；Insights / Settings 仍保留手動 rebuild 作為 override，但不能再把最新 derived state 完全變成使用者自己記得去按的 follow-up。
- 2026-04-15 之後，deterministic/Core Intelligence 的主路徑改為直接讀 `sessions`、`search_trails`、`query_families`、rollups、`refind_pages`、`compare_sets`、`reopened_investigations` 等 persisted entities / rollups，而不是再靠 `load_insights()` 這種整包 snapshot-first read model。若 repo 內仍保留舊 snapshot payload fallback，只能視為 legacy inert path，不再是 accepted shipping contract。
- （v0.4：Insights 頁沒有 runtime surface；佇列在 Settings → Background work，卡片只標「正在更新」。卡片順序見 screens-and-nav.md。）Insights 頁自己的頂部 runtime surface 只能是 digest，而不是第二個 Jobs。它應該先顯示 analysis snapshot，再把 runtime queue 收斂成一個小型摘要與 `Open Jobs` 入口，避免整頁一打開就被 runtime / retry / cancel chrome 吞掉主洞察內容。
- Insights 的內容分組必須符合 `spotlight -> research signals -> evidence / health`：最先看到的是 highlights / summary / top sites / browsing rhythm，接著才是 query groups、topic timeline、query evolution，最後才是 reference pages、source effectiveness、storage analytics 與 deterministic module health。`On This Day` 留在 Dashboard，不再佔據 `/intelligence` 的 spotlight 區。
- clear derived state 必須回傳按 stage 分組的清除數量報告：至少涵蓋 `visit-derived-facts` rows、daily rollup rows、structural rows、runtime rows；只有在該維護路徑真的清 enrichment 時才額外回 enrichment rows。報告也必須明講 canonical archive、manifests、rollback state 完全未被動到。
- full rebuild 不得先把 live derived snapshot 清空再等待後續重算完成；scope 內的 derived rows、snapshot payload 與 deterministic module runtime 狀態更新必須以同一個 archive transaction 原子替換，避免只清掉一半或留下不一致的 stale trace。這一輪 rebuild 仍必須留下 run-linked report 和 notes，避免 advanced intelligence 變成不可追蹤的黑盒。
- queue / progress persistence 也屬 recoverability contract：如果使用者突然關閉 app、程序崩潰或主機斷電，重新開啟後 Jobs 頁必須能誠實呈現上次停在哪個 job、是否已被 recover/requeue，以及最後一次 heartbeat / progress update；不可把 interrupted long-running work 假裝成從未發生。
- Top sites（Insights 與單日視圖）不計搜尋結果頁：在搜尋引擎上的搜尋算「搜尋」，列在 Searches / Frequent searches，不算對該網站的造訪；單日視圖的 Distinct sites 同理。網站詳情頁（某一網站在所選範圍內的造訪）仍計入該網站的所有造訪。2026-10-07 起這樣算，讓兩處 Top sites 的數字一致，也合乎 E2E 規格。
- 搜尋落地網站（stable sources）/ refind 類 surface 的 domain key 必須跟 canonical visit evidence 使用同一套 registrable-domain normalization；不能因為 `docs.example.com` / `www.example.com` 分裂而把同一來源錯拆成多個 source role。
- Dashboard 的 aggregate archive KPIs 仍以 archive-wide read model 為準；共享 profile scope 目前只保證影響 insight fetch、assistant retrieval 與 Explorer 預設 filter，不能誤寫成所有 dashboard 指標都已 profile-partitioned。
- Dashboard 的 `Browsing Rhythm` preview 固定以 calendar year 呈現，若 archive 內橫跨多個年份可切換年份；年份來源來自 `getDiscoveryTrend(..., 'day')` 的 `availableYears`，而不是把 hourly detail API 誤當成年視圖的 source of truth。year pager 必須遵守時間直覺：左箭頭看更早的年份、右箭頭看較新的年份；若選中的年份只覆蓋部分日期，卡片還要直接顯示該年份內實際有資料的起訖範圍。
- `Browsing Rhythm` 初次進頁時只顯示日曆熱力圖 shell；不得在 first paint 自動抓同日 digest / top sites / hourly detail。點日格後的 primary workflow 現在是進 `/intelligence/day/:date`；若 overview 保留任何 inline preview，也只能是 secondary information。
- `/intelligence` 頂部固定提供 `Insight Access` strip：使用者可直接輸入本地日曆日或 domain，打開完整 day/domain insights route。這條 strip 必須吃 shared href grammar，而不是再長出另一套局部 state / fetch story。
- M7 起，active intelligence entity 也必須統一吃 shared entity contract：`query family`、`refind page`、`session`、`trail` 正式有 first-class shared insights route；`reopened investigation`、`habit`、`stable source`、`friction`、`multi-browser diff`、`compare set` 等 surface 也都必須解析到單一 shared destination，而不是各自拼 `/explorer` deep-link。
- `session` / `trail` 在 Explorer 仍維持 browse-first canonical grouped view；shared insights route 只承接 reusable detail / explainability / evidence CTA，不得把 grouped Explorer 改成 route-only workflow。
- M8 起，`compare set` 也正式升格成 first-class shared insights route，`path flow` 則改成 stable `flowId` + typed `steps`；compare-set / path-flow 相關的 aggregate context 必須透過 additive `focusType` / `focusId` query grammar 在 shared non-overview routes 間流動，而不是回退成 consumer-local state。
- `refind` route 直接使用 encoded canonical URL 作 path identity；shared focus contract 只允許受限的 `focusType` / `focusId`，且 overview 不承接 focus。trusted external-output payload 可帶 structured entity targets 供 app-link reuse，而 `public snapshot` 仍維持 redacted。
- route 切換時必須丟棄過期 request；離開 `/intelligence` 後，上一個 scope / date range 的 section response 不得再 commit 回 UI，也不得偷偷繼續觸發後續 detail fetch。
- 2026-04-09 truth closeout：目前的 intelligence 支援邊界與未完成項，見 [../plan/m4-full-polish/intelligence-60-year-envelope.md](../plan/m4-full-polish/intelligence-60-year-envelope.md)。在該文件有真實 large-archive artifact 之前，不可把 PathKeep 寫成已完成「60 年資料量、所有 AI 開啟、仍可流暢使用全部功能」的最終性能背書。

### Profile-Scoped Insights（Profile 級別洞察篩選）

> v0.4：設定檔篩選在 Insights 右上角（`?profile=`，兩個以上有瀏覽紀錄的設定檔才出現），不是 topbar 的共享 scope；路由是 `/browsing/insights`、`/browsing/insights/day|site|search|page/…`。site、search、page 帶著設定檔，day 涵蓋所有設定檔。下面以 `/intelligence` 為準的段落是舊前端的。

洞察系統支援以特定瀏覽器 profile 為範圍查看洞察資料，增強現有的 shared profile scope 功能。

- 透過 topbar 的共享 profile scope 選擇特定 profile 後，Insights 頁面的可篩選 surface 自動切換為 scoped view。
- **可篩選的 surface**：insight cards、topic timeline、query groups、threads、query ladders、reference pages、source effectiveness、periodic summaries。
- **仍維持 archive-wide 的資料**：Dashboard KPIs、storage analytics、growth signal。
- Insights 頁面在 scoped 模式下必須以 callout 或 badge 明確標示「目前為 profile-scoped view，部分統計仍為 archive-wide」，避免用戶誤解。
- 切換 scope 不產生新 route，沿用 shell chrome 的 shared scope 或 query string `profileId`，保持與 Explorer / Assistant 的 scope 語法一致；若頁面 URL 已帶明確 `profileId`，它優先於 shared scope。
- 從 Insights 回 Explorer 的 drilldown，包括 Site Analytics、Topic Timeline、Reference Pages 與 explain citations，都必須保留目前 `profileId`；不能從 scoped view 悄悄掉回 archive-wide 搜尋。Dashboard 的 On This Day 也必須沿用同樣的 scope honesty，但不再屬於 `/intelligence` route grammar。
- Day Insights 現在是正式 route `/intelligence/day/:date`；它只使用本地日曆日 path + `profileId` query，並在返回 Explorer evidence 時固定帶 `start=end=<date>` exact-day window。
- Domain Deep Dive 現在是正式 route `/intelligence/domain/:domain`，user-facing IA 視為 `Domain Insights`；它必須沿用與 `/intelligence` 相同的 `range` / `start` / `end` / `profileId` query contract，讓 domain drilldown 可重整、可分享、可返回原本的 scoped overview。
- day/domain 的 primary interaction 採 `Insights first`：overview card、Dashboard、Explorer 與其他 active surface 若已經握有這兩種 entity，就應優先帶去完整 insights route；Explorer evidence 仍保留，但降為 secondary CTA。
- 導航規則 → `docs/design/screens-and-nav.md` §Profile-Scoped Insights

### V1.5+ 洞察功能

以下功能放在 V1 之後迭代，但架構上第一天就預留位置。

- **Learning Trajectory**：對某個主題的瀏覽是在入門探索、工具比較、還是已經進入實作？
- **Burst Detection**：短期內某個主題的訪問量突然暴增。
- **Curiosity Graph**：概念跳轉圖 — 哪些概念是你的「橋樑節點」？
- **Rediscovery Pain**：明明以前找過的東西，又得重新搜一遍。
- **Session Archetypes**：session 分成 learn、debug、compare、buy、monitor、entertain。
- **Faceted Profile**：你是什麼樣的資訊使用者？docs-first 還是 forum-first？
- **Narrative Arc**：最近一段時間的瀏覽濃縮成一段敘事。

### 約束

- 不做人格評判型分析。
- 不對健康/政治/宗教/性向等敏感維度做推斷。
- 背景分析不能讓 app 變慢或風扇狂轉。Embedding 增量處理，LLM 按需觸發。

---

## 5. AI Provider 配置

**作為**用戶，**我想要**靈活配置 AI 模型的來源，**以便**用 Ollama、LM Studio、或雲端 API 來驅動 embedding 和 LLM 功能。

### 需求要點

- 概念模型：
  - **請求格式**（Request Format）= API 協議，如 OpenAI-compatible, Anthropic, Google
  - **Provider** = 請求格式 + Base URL + API Key + 可用模型列表 + 模型配置
  - 用戶可以創建多個 Provider
  - Provider 可以被啟用/禁用（v0.4 的 Settings → AI：選用、新增、就地編輯、連線測試與移除，沒有停用開關；移除連同金鑰一起刪）
- 預設 Provider preset：Ollama, LM Studio, OpenAI, Anthropic, Google
- 所有 preset 都支援自定義 Base URL
- Embedding 和 LLM 分別配置：兩者可以用不同的 Provider 和模型。
- **底層使用 rig.rs** 作為統一的 AI 框架，處理所有 provider 的請求格式和通信。
- （v0.4：編輯對話框在本地改，按「儲存」才寫入；金鑰欄留空就保留已存的，填了才換。）Settings 的 provider editor 採本地 draft + explicit save：欄位編輯不應在每次輸入時直接落盤或觸發 blocking overlay；secret store / clear 仍保留獨立明確動作。
- day-one provider matrix：
  - chat / assistant：OpenAI-compatible、Anthropic、Google、Ollama、LM Studio
  - embeddings：OpenAI-compatible、Google、Ollama、LM Studio
  - Anthropic 在 day one 只作 chat provider，不作 embedding provider
- provider connection test 必須回傳 latency、capability report、error code、action hint、retry hint，而不是只有 pass / fail。 2026-10-09 起 Settings → AI 失敗時依 error code 用使用者的語言寫原因（金鑰不被接受、連不上那個位址、被限流、沒有那個模型、這個服務不能用在這裡、服務已關閉），不認得的 code 才引用後端的訊息；`ask.spec` 驗錯的金鑰與沒有東西在聽的位址。
- 2026-10-12（`WORK-AI-SERVICES-2026-10`）：
  - **位址**：LM Studio、Ollama 自己的視窗顯示的位址不帶 `/v1`（`http://127.0.0.1:1234`、`http://localhost:11434`），也有人貼上整個端點（`…/v1/embeddings`）。OpenAI 相容的呼叫一律經 `openai_api_root`：LM Studio、Ollama 的位址沒有路徑就補 `/v1`，結尾的 `/embeddings`、`/chat/completions` 去掉，`localhost` 照舊固定成 IPv4。其他格式的路徑不動（雲端服務可能放在任何路徑下）。
  - **錯誤照原話**：LM Studio 對它不服務的路徑回 HTTP 200 加 `{"error": …}`，不是 404。2xx 但有 `error`、沒有 `data` 的回覆算失敗，顯示服務的原話；讀不懂的回覆附前 300 個字。錯誤碼多一個 `bad-endpoint`（LM Studio 的「Unexpected endpoint」與一般的 404）：寫成「這個位址有服務在跑，但不是它的 API」，並說 LM Studio、Ollama 的位址通常以 `/v1` 結尾。連線測試只在沒有回覆時報 `network-error`。服務回了無法分類的錯誤時，`provider-error` 的訊息只帶服務的 `error` 字串、`error.message` 或回覆本文，去掉頭尾空白。
  - **LM Studio 語意搜尋模型**：儲存或選用服務後，先向設定的 API 路徑讀取模型 ID，再從同一台服務的 `/api/v0/models` 補上種類。測試連線或建索引時，收到拒絕才讀這份清單。找不到完全相同的 ID 是 `bad-model`，列為 `llm` 或 `vlm` 是 `not-embedding-model`，即使名稱裡有 embed 或已載入也一樣。列為 `embeddings` 的模型可以按需載入。種類不明時不猜。[欄位與錯誤碼](../architecture/desktop-command-surface.md#ai-provider-checks)。
    - **畫面怎麼說**（2026-12-19）：LM Studio 對找不到的模型和當成聊天模型載入的模型回同一句「No models loaded」，畫面原本寫成「無法連線。服務回傳了錯誤：embedding service unavailable: …」。現在 Settings → AI 在三個地方說同一件事：儲存後的檢查、「測試連線」的結果、建立索引暫停時。是聊天模型時寫「{服務} 把 {模型} 當成聊天模型，不能用它建立索引。按『編輯』，從清單裡選一個嵌入模型。」；找不到時沿用「服務上沒有叫 {模型} 的模型」。建立索引遇到這兩種情況會立刻暫停，不重試，因為等多久都不會變；其他拒絕照舊重試三次。建立索引因為同一個原因暫停時，儲存後的檢查那句就不再顯示，免得同一句紅字出現兩次；暫停那句重開 app 後還在，所以留它。按「測試連線」得到的結果照樣顯示。背景工作頁那筆暫停的工作也寫原因，並指到 設定 › AI。
    - **「無法連線」只用在真的連不上**：測試失敗時只顯示原因那一句，不再每句前面都加「無法連線」；連不上時用 `network-error` 那句（「連不上 {位址}…」）。測試本身沒能跑（指令出錯）才寫「沒能完成測試。」。服務回了認不得的錯誤時，引用的是服務自己的話，不帶 PathKeep 內部的英文前綴。
  - **模型清單**：`list_ai_provider_models` 依格式問服務有哪些模型——LM Studio `/api/v0/models`（有種類 llm / vlm / embeddings、是否已載入、載入的與最大的 context 長度；舊版退回 `/v1/models`）、Ollama `/api/tags` + `/api/show`（capabilities、`<arch>.context_length`）+ `/api/ps`（載入中的 context）、Anthropic `/v1/models`、Google `/v1beta/models`（`supportedGenerationMethods`、`inputTokenLimit`；金鑰放 header，不放網址）、其他 OpenAI 相容 `/models`（只有 id；id 裡有 embed 才當 embedding 模型，其餘標「不知道」，不猜）。表單填好位址（雲端服務再加金鑰）就讀，只列跟用途相符的模型（聊天：chat 與不知道；embedding：embedding 與不知道），每個標出是否已載入、能讀多少；仍可直接打名稱。讀不到時說原因，照樣可以手打。還沒存的服務也能讀：請求帶表單的格式、位址與打的金鑰，沒打金鑰時用已存服務的金鑰。
  - **內建模型**：Settings 寫出它是 `potion-multilingual-128M`（model2vec 靜態模型，256 維），隨 PathKeep 提供、在這台電腦上跑；2026-10-16 起標籤寫「App 內建靜態模型」，說明寫明它是靜態嵌入（static embedding）模型：同一個字詞到哪裡意思都一樣，所以非常快，但找意思相近的頁面不如一般的上下文嵌入（contextual embedding）模型；想用後者就新增嵌入服務（LM Studio、Ollama 等）。引導的「本機語意搜尋」與 History 的語意搜尋狀態也寫「靜態」。PathKeep 不內建推理引擎（2026-10-16 用戶決定，[inapp-transformer-embedding-tradeoff.md](../architecture/inapp-transformer-embedding-tradeoff.md)）。只有這一個：模型檔的驗證照它的雜湊，換別的 repo 不支援（`DEFAULT_STATIC_MODEL_FILES`）。
  - **換模型不自動重建**（2026-10-15 改，`WORK-AI-INDEX-CONTROL`；之前存檔就重建、下一個工作一開始就刪舊索引，搜尋變差好幾個小時）：索引屬於「服務 + 模型」。編輯對話框換模型時，存檔前說新模型需要自己的索引、幾次造訪（`estimate_reembed`），存檔什麼都不跑。Settings → AI 在語意搜尋下說這個模型還沒有索引、建好之前搜尋繼續用哪個，按「建立索引」才開始；建好之前搜尋讀上一個完整的索引，建好才換過去並刪掉舊的（規則見 §1、§6）。
  - **存檔只檢查，不跑模型**（2026-10-15）：新增或編輯服務後讀一次它的模型清單（LM Studio、Ollama 讀清單不會載入模型），說連得上、有沒有這個模型；真正跑一次模型的連線測試只在按「測試連線」時做。之前存檔就自動測試：LM Studio 開著「JIT 載入新模型時卸載上一個」時，同時存 embedding 與聊天服務會讓兩個模型互相踢掉，兩邊都報錯。
- secret clear 只清除 credential，不刪除 provider preset / model selection，讓使用者能先保留配置再補 key。
- **API key 是可選的，不是前置條件**：本地 / LAN 自架 provider（LM Studio、Ollama、llama-server…）不需要 key。PathKeep 絕不因「沒存 key」就自行擋下 provider 呼叫——`resolve_provider_runtime` 在缺 key 時照常 resolve（`api_key: Option<SecretString>` 為 `None`），transport 對缺 / 空白 key 完全不送 `Authorization` header（不送空的 `Bearer `）。只有 provider 自己回傳的錯誤（真正的 401/403…）才算失敗。雲端 provider 需要 key 時，由它自己的 401 帶出，而不是我們的 precondition。
  - 新增服務的表單照這條：位址在這台電腦上（localhost / 127.0.0.1 / [::1]）時，API key 欄寫「可不填」但仍可輸入（vLLM、LiteLLM 這類本機伺服器可能要 key）；之前整欄停用，連要 key 的本機伺服器也設定不了。雲端服務仍必填。
  - **存好的金鑰只送到它存的那台伺服器**（Claude 2026-11-27 定，用戶不在時；最後一輪審查找到：之前改了位址、還沒按儲存，模型欄就把存好的金鑰送去新位址抓模型清單）。服務種類一樣、位址的 scheme、主機與連接埠也跟存的一樣，才帶存好的金鑰；同一台伺服器換路徑照樣帶。位址換到別台伺服器或換了服務種類，金鑰欄說存好的金鑰不會送過去；要金鑰的服務要輸入新的金鑰才列模型、才能儲存；不要金鑰的服務（LM Studio、Ollama，以及位址在這台電腦上的服務）照樣能存，存的時候刪掉舊金鑰。模型欄等打字停下 0.5 秒才問，服務種類、位址和金鑰一起等，所以先改位址再輸入金鑰時，金鑰不會送到改之前的位址。後端 `list_ai_provider_models` 自己也照這條檢查，畫面算錯也送不出去。
  - 已知 transport 細節：OpenAI-compatible embeddings 走我們自管的 reqwest `/v1/embeddings`，缺 key 真正省略 header；rig 0.34 的 openai/anthropic/gemini chat client 在 `.api_key()` 後一定會帶 auth header（上游限制），keyless local model 會忽略它，仍可運作。
  - FE（2026-10）：Settings → AI 與 onboarding 第 6 步共用「新增 AI 服務」表單（`src/features/ai-setup/`）。按下新增時依序：把 provider 寫進 config 並選為目前服務（同時打開 `ai.enabled` 與 `assistantEnabled`）→ 有填 key 才存進鑰匙圈 → 讀一次模型清單檢查（不跑模型）。Settings → AI 另有語意搜尋的「模型」選單：內建的靜態模型，或使用者加的 embeddings 服務（`embeddingProviders`，同一個表單，用途是 embedding）。

---

## 6. AI 計算任務系統（Job Queue）

**作為**用戶，**我想要** AI 相關的計算在背景自動運行，不阻塞我的操作，並且能控制它的行為。

### 任務生命週期

- **索引任務產生**：使用者明確建立或繼續；備份後的增量更新另受下方完整性與去重規則約束。
- **任務排隊**：任務加入隊列，按優先級和產生時間排序。
- **執行**：在背景異步執行，不阻塞 UI。
- **成功**：結果寫入對應的表，標記任務完成。
- 建立索引遇到**服務不可用**時，若 LM Studio 的清單顯示找不到模型（`bad-model`）或模型用於聊天（`not-embedding-model`），立即暫停，不自動重試。設定與工作清單都會帶 [`modelError`](../architecture/semantic-index-control.md#service-pauses)。手動繼續會清除原因，若模型仍有同樣的問題，第一次嘗試就會再次暫停。沒有這兩種判定時，服務拒絕、連不上或逾時仍按原本的間隔重試，關閉畫面也一樣。一般建立索引最多嘗試三次，分別等 30 秒和 60 秒再試。用完次數後進入 `paused`，有回覆時保留服務原話，連線失敗時保留錯誤鏈。資料庫、程式或無效設定的錯誤才是 `failed`。
- **暫停**：單獨暫停與暫停整個佇列都停在最後已寫入磁碟的一批。瀏覽紀錄的語意索引不等服務正在算的那一批回來（最多 250 毫秒就停），停下前先發布已經讀完的頁。執行中用 `stop_requested = 2` 請求暫停，1 仍是取消；等待中與 stale 工作立即變成 `paused`。重開 app 保持暫停，繼續沿用 payload 與游標。
- queue persistence 現在存在 `derived/intelligence.db` 的 `ai_jobs` / `intelligence_jobs`；sidecar 只保存可重建的 embedding / vector 資產，不承擔 job state。
- queue state 精確包含 `queued`、`running`、`succeeded`、`failed`、`paused`、`cancelled`、`stale`。
- replay 只允許 `failed` / `cancelled` / `paused` / `stale` 工作；執行中能協作取消或暫停。暫停後 replay 是繼續，游標不歸零。
- `error_code` 記暫停來源：`user-paused` → `pausedBy: user`，`service-unavailable` → `service`，NULL → `queue`。恢復整個佇列只恢復 NULL 來源，使用者或服務暫停的工作要個別繼續。
- 使用者建立所選「服務 + 模型」的索引時，先取消其他組合的有效工作；同組合若有暫停工作就繼續，其餘有效工作直接回傳，不多排。有效包含 queued、running、paused、stale；實際索引 writer 與清理串行執行，取消中的 writer 確認停止後才開始下一個。
- 備份後自動更新是可關閉的獨立設定，不隨開啟語意搜尋自動開啟。只有所選組合的 ledger 是 `ready` 且沒有同組合的有效工作才排增量；否則安靜略過，不在備份報告加警告。取消或暫停第一次填補後，備份不得代替使用者繼續。
- 關掉語意搜尋（或 AI）時，等待中、暫停和執行中的建置全部取消，不再送頁面文字給嵌入服務；重新開啟 app 也不會接著送。已經存下的向量留著，再打開語意搜尋時從那裡接著建。清除索引的工作照樣做完。
- 建置開始寫 `building`，清除開始寫 `clearing`；完整填補成功才寫 `ready`，清除成功寫 `cleared`。暫停、取消、失敗、工作集更新與啟動時回收未完成建置都寫 `incomplete`。沒有到結尾就不能被當作完成。
- 舊版工作只存服務、沒存模型；新工作在既有 JSON payload 存模型快照，不改 schema。舊游標已前進又沒有模型時取消工作、保留部分索引；重新建立增量工作補缺。未開始的舊工作在首次執行前綁定目前模型。

### 任務類型

- **Embedding 計算**：已交付（W-AI-4）；分段、可接著做的建置把向量寫進 `derived/semantic-index/`，gated on `semantic_index_enabled`。re-embed scope 分 `incremental` / `working-set` / `full`；重建前先說要重新索引幾個頁面（`estimate_reembed`）。2026-10-08 拿掉了時間估計：它用已移除的 candle 引擎的速度（1.25 頁 / 秒）計算，實際跑的是內建靜態模型，10 萬頁說要約 22 小時、實際幾分鐘。
- **Content-fetch（readable content / og:image）**：已交付（W-ENRICH）但 **egress hard-default-OFF**（`content_fetch_enabled`，預設關）；開啟後背景抓取頁面內容做內容增強，SSRF-guarded、無 cookie/Referer、per-host rate-limited（見 [ai-security-posture.md](../architecture/ai-security-posture.md) §4）。
- **Insight 計算**：計算各洞察模塊的結果。
- **LLM 摘要生成**：生成 topic 命名、對比式摘要、定期總結等（有 LLM provider 時加值，無 provider 退 deterministic）。

### 用戶控制

- 在 UI 中可以看到：
  - 當前隊列中有多少待處理任務
  - 正在運行的任務和進度
  - 最近完成/失敗的任務
- 可以調整**同時執行的併發任務數量**。
- 可以一鍵暫停 / 恢復所有計算。
- 可以手動觸發「掃描數據庫，把所有需要處理但還沒處理的記錄加入隊列」。
- 可以清理失敗的任務或重新排隊。

### 設計原則

- 計算任務系統完全獨立於核心備份流程 — 備份不等待 AI 計算完成。
- 計算結果存入獨立的 intelligence projection / sidecar — 即使清空所有計算結果，重跑一遍就能恢復。
- AI surface 預設關閉、consent-gated（master `ai.enabled` + 各 sub-flag）；未開時 AI provider、semantic index、assistant、MCP、content-fetch controls 維持 off / honest disabled state，不在背景觸發或 egress。
- semantic index 必須支援三種明確操作：incremental catch-up、full rebuild、clear-only；這三者都要留下 run / queue trace，且不能影響 canonical archive facts。
- v1 invalidation contract 先以 honest stale detection + manual rebuild 落地：import / rollback / visibility change / approved enrichment freshness 改變時，UI 必須把 index state 標成 stale。是否自動 re-enqueue rebuild 屬後續 work，不可假裝 day-one 已完成。
- queue payload 必須凍結 enqueue 當下的 provider / model 選擇，避免使用者之後改設定時，同一個 queued job 漂移成不同的執行語義。
- M5-A 起的 queue/runtime surface 現在必須在 archive 解鎖且 queue 未暫停時自動背景執行：AI index job、retry/replay 後的 AI queue，以及 deterministic / enrichment runtime job 都不能再卡住前台 UI。Maintenance / Intelligence 只保留摘要或 rebuild / clear 入口，而 dedicated Jobs 頁則作為 always-on log / retry / cancel / progress / recovery surface。
- deterministic rebuild 屬於 baseline intelligence，可選 enrichment 只是在後面補更多證據。兩者同時排隊時，deterministic rebuild 必須先跑，避免使用者看到 queue 很忙，但無 AI 的 Insights 仍然完全不可用。
- automatic post-backup/import deterministic refresh 仍不得重新把 network enrichment 塞回 inline backup critical path；content-fetch 類網路工作必須留在 queue 裡獨立處理，且只有在 `content_fetch_enabled` 開啟時才會 enqueue / egress。
