//! The words an exported conversation writes, in the window's language, and
//! how it writes numbers, sizes, durations and times. The file has to be read
//! offline and long after, so it carries its own copy of the reader's copy:
//! each string here is the reader's own (`src/lib/i18n/messages/agent-reader.ts`,
//! `agent-chats.ts`, `data-kinds.ts`), and the formats follow the window's
//! (`src/lib/i18n/format.ts`, `features/agent-reader/reader-words.ts`).
//!
//! Responsibilities: the words and number formats of the Markdown and HTML
//! exports. Not responsible for: where they go on the page (`export_html.rs`
//! and its modules).
use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Timelike};

/// The window may pass its resolved language for a portable, offline reader.
#[derive(Clone, Copy, Default, serde::Deserialize)]
pub enum ExportLocale {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-CN")]
    Simplified,
    #[serde(rename = "zh-TW")]
    Traditional,
}

impl ExportLocale {
    fn words<'a>(self, en: &'a str, cn: &'a str, tw: &'a str) -> &'a str {
        match self {
            Self::English => en,
            Self::Simplified => cn,
            Self::Traditional => tw,
        }
    }
    /// English's one/other plural; Chinese has one form.
    fn count<'a>(self, n: u64, one: &'a str, other: &'a str, cn: &'a str, tw: &'a str) -> &'a str {
        self.words(if n == 1 { one } else { other }, cn, tw)
    }

    /// The Markdown export's headings and fold labels.
    pub(in crate::chats) fn label(self, kind: &str) -> &str {
        match kind {
            "user" => self.words("You", "你", "你"),
            "assistant" => self.words("Assistant", "助理", "助理"),
            "callResult" => self.words("Tool result", "工具结果", "工具結果"),
            "thinking" => self.words("Thinking", "思考过程", "思考過程"),
            "attachment" => self.words("Attachment", "附件", "附件"),
            "compaction" => self.words("Context compacted", "上下文已压缩", "上下文已壓縮"),
            "context_edit" => self.words("Context edited", "上下文已编辑", "上下文已編輯"),
            "unresolved_parent" => {
                self.words("Earlier branch unresolved", "无法确认先前分支", "無法確認先前分支")
            }
            "apiError" => self.words("API error", "API 错误", "API 錯誤"),
            "retry" => self.words("Retry", "重试", "重試"),
            "interrupted" => self.words("Interrupted", "已中断", "已中斷"),
            _ => kind,
        }
    }

    pub(super) fn lang(self) -> &'static str {
        self.words("en", "zh-CN", "zh-TW")
    }

    // The header.
    pub(super) fn untitled(self) -> &'static str {
        self.words("Untitled conversation", "没有标题的对话", "沒有標題的對話")
    }
    pub(super) fn tool(self, harness: &str) -> String {
        match harness {
            "claude-code" => "Claude Code".into(),
            "codex" => "Codex".into(),
            "pi" => "Pi".into(),
            "deepseek" => "DeepSeek Harness".into(),
            "antigravity" => "Antigravity".into(),
            "devin" => "Devin".into(),
            other => other.into(),
        }
    }
    pub(super) fn loose_folders(self) -> &'static str {
        self.words("Loose folders", "零散文件夹", "零散資料夾")
    }
    pub(super) fn no_folder(self) -> &'static str {
        self.words("Folder not recorded", "没有记录文件夹", "沒有記下資料夾")
    }
    pub(super) fn agent_time(self, ms: Option<f64>) -> String {
        match ms {
            Some(ms) => format!("Agent {}", self.duration(ms)),
            None => self
                .words(
                    "Agent time not recorded",
                    "没有 Agent 工作时间记录",
                    "沒有 Agent 工作時間紀錄",
                )
                .into(),
        }
    }
    pub(super) fn only_in_pathkeep(self, tool: &str, time: &str) -> String {
        match self {
            Self::English => format!(
                "{tool} has deleted this conversation; this is the version PathKeep saved {time}."
            ),
            Self::Simplified => {
                format!("{tool} 已经删掉这段对话；这是 PathKeep 在 {time} 存下的版本。")
            }
            Self::Traditional => {
                format!("{tool} 已經刪掉這段對話；這是 PathKeep 在 {time} 存下的版本。")
            }
        }
    }
    pub(super) fn unparsed(self, n: u64) -> String {
        match self {
            Self::English if n == 1 => {
                format!("{n} record couldn’t be read into the conversation. It is kept as it is.")
            }
            Self::English => format!(
                "{n} records couldn’t be read into the conversation. They are kept as they are."
            ),
            Self::Simplified => format!("有 {n} 条记录没能整理进对话，原样保存着。"),
            Self::Traditional => format!("有 {n} 筆紀錄沒整理進對話，原樣存著。"),
        }
    }
    pub(super) fn unread_end(self) -> &'static str {
        self.words(
            "The end of the file couldn’t be read into the conversation. It is kept as it is.",
            "文件末尾有一段没能整理进对话，原样保存着。",
            "檔案結尾有一段沒整理進對話，原樣存著。",
        )
    }

    // Who wrote a prompt.
    pub(super) fn you(self, time: Option<String>) -> String {
        self.dated(self.words("You", "你", "你"), time)
    }
    pub(super) fn program(self, time: Option<String>) -> String {
        self.dated(self.words("Sent by a program", "程序发送", "程式送出"), time)
    }
    pub(super) fn command(self, time: Option<String>) -> String {
        self.dated(self.words("Your command", "你执行的命令", "你執行的指令"), time)
    }
    fn dated(self, who: &str, time: Option<String>) -> String {
        match time {
            Some(time) => format!("{who} · {time}"),
            None => who.into(),
        }
    }
    pub(super) fn command_output(self) -> &'static str {
        self.words("Output", "输出", "輸出")
    }
    pub(super) fn version(self, current: Option<u64>, count: u64) -> String {
        let current = current.map_or("–".into(), |n| n.to_string());
        match self {
            Self::English => format!("Version {current} of {count}"),
            _ => format!("第 {current} / {count} 版"),
        }
    }

    // A thought, text the tool added, a role with no look of its own.
    pub(super) fn thought(self, ms: Option<f64>) -> String {
        match ms {
            Some(ms) => {
                format!("{}{}", self.words("Thought for ", "思考了 ", "思考了 "), self.duration(ms))
            }
            None => self.words("Thinking", "思考过程", "思考過程").into(),
        }
    }
    pub(super) fn added(self, bytes: u64) -> String {
        format!(
            "{} · {}",
            self.words("Text the tool added", "工具加入的文字", "工具加入的文字"),
            self.bytes(bytes)
        )
    }

    // Tool calls.
    /// "Used 2 tools", with "ran 3 commands" when Codex ran some (`Operation::Command`), or
    /// just the commands for a group that has nothing else.
    pub(super) fn tools(self, n: u64, commands: u64) -> String {
        let used = match self {
            Self::English => format!("Used {n} {}", if n == 1 { "tool" } else { "tools" }),
            _ => format!("用了 {n} 次工具"),
        };
        let ran = match self {
            Self::English => format!(
                "{} {commands} {}",
                if n == 0 { "Ran" } else { "ran" },
                if commands == 1 { "command" } else { "commands" }
            ),
            Self::Simplified => format!("执行了 {commands} 条命令"),
            Self::Traditional => format!("執行了 {commands} 條指令"),
        };
        match (n, commands) {
            (_, 0) => used,
            (0, _) => ran,
            _ => format!("{used} · {ran}"),
        }
    }
    /// A command Codex ran, where a tool's name goes.
    pub(super) fn ran_command(self) -> &'static str {
        self.words("command", "命令", "指令")
    }
    /// An output kept without its call, where a tool's name goes.
    pub(super) fn tool_output(self) -> &'static str {
        self.words("tool output", "工具输出", "工具輸出")
    }
    pub(super) fn changed(self, added: u64, removed: u64) -> String {
        match self {
            Self::English => format!("changed +{added} −{removed} lines"),
            _ => format!("改了 +{added} −{removed} 行"),
        }
    }
    pub(super) fn not_succeeded(self, n: u64) -> String {
        format!("{n} {}", self.count(n, "didn’t succeed", "didn’t succeed", "次没成功", "次沒成功"))
    }
    pub(super) fn failed(self) -> &'static str {
        self.words("Failed", "失败", "失敗")
    }
    pub(super) fn denied(self) -> &'static str {
        self.words("You denied it", "你拒绝了", "你拒絕了")
    }
    pub(super) fn not_made(self) -> &'static str {
        self.words("Proposed change, not made", "提出的修改，没有完成", "提出的修改，沒有完成")
    }
    pub(super) fn no_output(self) -> &'static str {
        self.words("This tool has no output.", "这个工具没有输出。", "這個工具沒有輸出。")
    }
    pub(super) fn shortened(self) -> &'static str {
        self.words(
            "Shortened here; the raw record has all of it.",
            "这里只显示一部分；原始记录里有全文。",
            "這裡只顯示一部分；原始紀錄裡有全文。",
        )
    }

    // Subagents.
    pub(super) fn subagent(self) -> &'static str {
        self.words("subagent", "子代理", "子代理")
    }
    pub(super) fn subagents(self, n: u64) -> String {
        match self {
            Self::English => format!("Sent {n} {}", if n == 1 { "subagent" } else { "subagents" }),
            Self::Simplified => format!("派出 {n} 个子代理"),
            Self::Traditional => format!("派出 {n} 個子代理"),
        }
    }
    pub(super) fn agent_hours(self, ms: f64) -> String {
        format!("{} {}", self.words("Agent-hours", "总工时", "總工時"), self.duration(ms))
    }
    pub(super) fn unplaced(self, n: u64) -> &'static str {
        self.count(
            n,
            "A subagent of this conversation, at a step the tool didn’t record",
            "Subagents of this conversation, at steps the tool didn’t record",
            "这段对话的子代理，工具没记下是哪一步派出的",
            "這段對話的子代理，工具沒記下是哪一步派出的",
        )
    }
    pub(super) fn list_separator(self) -> &'static str {
        self.words(", ", "、", "、")
    }

    // Where the context changed.
    pub(super) fn compaction(self, tokens: Option<u64>) -> String {
        match (self, tokens) {
            (Self::English, Some(n)) => {
                format!("The context was compacted here (about {} tokens before)", self.compact(n))
            }
            (Self::Simplified, Some(n)) => {
                format!("上下文在这里压缩了（压缩前约 {} token）", self.compact(n))
            }
            (Self::Traditional, Some(n)) => {
                format!("上下文在這裡壓縮了（壓縮前約 {} token）", self.compact(n))
            }
            (_, None) => self
                .words("The context was compacted here", "上下文在这里压缩了", "上下文在這裡壓縮了")
                .into(),
        }
    }
    pub(super) fn compaction_body(self) -> &'static str {
        self.words(
            "From here on, the Agent only sees a summary of what came before; PathKeep keeps all of it above.",
            "从这里开始，Agent 只看得到前面的摘要；上面的完整内容 PathKeep 都留着。",
            "從這裡開始，Agent 只看得到前面的摘要；上面的完整內容 PathKeep 都留著。",
        )
    }
    pub(super) fn show_summary(self) -> &'static str {
        self.words("See the summary the Agent got", "看 Agent 拿到的摘要", "看 Agent 拿到的摘要")
    }
    pub(super) fn hide_summary(self) -> &'static str {
        self.words("Hide the summary", "收起摘要", "收起摘要")
    }
    pub(super) fn context_edit(self) -> &'static str {
        self.words(
            "The tool edited its context here.",
            "工具在这里改了它的上下文。",
            "工具在這裡改了它的上下文。",
        )
    }
    pub(super) fn missing_parent(self) -> &'static str {
        self.words(
            "The record this one follows isn’t in the archive, so what came before it may be missing.",
            "这条记录接在一条存档里没有的记录后面，前面的内容可能不全。",
            "這筆紀錄接在一筆存檔裡沒有的紀錄後面，前面的內容可能不全。",
        )
    }

    // What the tool noted.
    pub(super) fn notice(self, code: &str) -> String {
        match code {
            "interrupted" => {
                self.words("You interrupted this turn", "你中断了这一轮", "你中斷了這一輪")
            }
            "retry" => {
                self.words("The tool retried a request", "工具重试了一次请求", "工具重試了一次請求")
            }
            "apiError" => {
                self.words("The API returned an error", "API 返回了错误", "API 回傳了錯誤")
            }
            _ => {
                return match self {
                    Self::English => format!("The tool noted “{code}”"),
                    Self::Simplified => format!("工具记下了“{code}”"),
                    Self::Traditional => format!("工具記下了「{code}」"),
                };
            }
        }
        .into()
    }

    // A turn's end.
    pub(super) fn footer(
        self,
        duration: &str,
        usage: Option<&str>,
        model: Option<&str>,
        interrupted: bool,
    ) -> String {
        let turn = self.words("This turn", "这一轮", "這一輪");
        if interrupted {
            let mut text =
                format!("{turn} {duration} · {}", self.words("interrupted", "中断了", "中斷了"));
            if let Some(usage) = usage {
                text.push_str(" · ");
                text.push_str(usage);
            }
            return text;
        }
        let usage = usage.unwrap_or(self.words("No usage record", "没有用量记录", "沒有用量紀錄"));
        match model {
            Some(model) => format!("{turn} {duration} · {usage} · {model}"),
            None => format!("{turn} {duration} · {usage}"),
        }
    }
    pub(super) fn tokens(self, n: u64) -> String {
        format!("{} {}", self.compact(n), self.words("tokens", "token", "token"))
    }
    pub(super) fn token_kinds(self, output: u64, input: u64, write: u64, read: u64) -> String {
        let [o, i, w, r] = [output, input, write, read].map(group);
        match self {
            Self::English => {
                format!("Output {o} · Input {i} · Cache write {w} · Cache read {r}")
            }
            Self::Simplified => format!("输出 {o} · 输入 {i} · 写入缓存 {w} · 读取缓存 {r}"),
            Self::Traditional => format!("輸出 {o} · 輸入 {i} · 寫入快取 {w} · 讀取快取 {r}"),
        }
    }

    // Attachments.
    pub(super) fn image(self) -> &'static str {
        self.words("Image", "图片", "圖片")
    }
    pub(super) fn file(self) -> &'static str {
        self.words("File", "文件", "檔案")
    }
    /// Why PathKeep doesn't have an attachment, by the backend's reason.
    pub(super) fn missing(self, reason: &str) -> String {
        match reason {
            "missing" | "not_found" => self.words(
                "the file was gone before PathKeep backed it up, so PathKeep doesn’t have it",
                "备份前文件就不在了，所以 PathKeep 没有它",
                "備份前檔案就不在了，所以 PathKeep 沒有它",
            ),
            "remote" | "remote_unavailable" => self.words(
                "it is on a server, and PathKeep doesn’t download it",
                "它在服务器上，PathKeep 不会下载",
                "它在伺服器上，PathKeep 不會下載",
            ),
            "outside" | "outside_roots" => self.words(
                "it is outside the folders PathKeep reads, so PathKeep didn’t keep it",
                "它在 PathKeep 读取的文件夹以外，所以没有保存",
                "它在 PathKeep 讀取的資料夾以外，所以沒有存下",
            ),
            "denied" => self.words(
                "PathKeep wasn’t allowed to read it",
                "PathKeep 没有权限读取它",
                "PathKeep 沒有權限讀它",
            ),
            "unsupported" => self.words(
                "PathKeep can’t keep this kind of attachment yet",
                "PathKeep 还不能保存这种附件",
                "PathKeep 還不能存這種附件",
            ),
            "damaged" => self.words(
                "the saved file doesn’t match what the tool recorded, so PathKeep left it out",
                "存下的文件跟工具记下的不符，所以 PathKeep 没有放进来",
                "存下的檔案跟工具記下的不符，所以 PathKeep 沒有放進來",
            ),
            "changing" => self.words(
                "it kept changing while PathKeep backed it up, so PathKeep doesn’t have it yet",
                "备份时它一直在变，所以 PathKeep 还没有它",
                "備份時它一直在變，所以 PathKeep 還沒有它",
            ),
            "unresolved" => self.words(
                "the tool didn’t keep it in the conversation’s records, so PathKeep doesn’t have it either",
                "工具没有把它存进对话记录，所以 PathKeep 也拿不到",
                "工具沒有把它存進對話紀錄，所以 PathKeep 也拿不到",
            ),
            _ => {
                return match self {
                    Self::English => format!("PathKeep doesn’t have it ({reason})"),
                    Self::Simplified => format!("PathKeep 没有它（{reason}）"),
                    Self::Traditional => format!("PathKeep 沒有它（{reason}）"),
                };
            }
        }
        .into()
    }

    // Numbers, the way the window writes them.

    /// "12 s", "3 min 20 s", "48 min", "2 h 5 min" (`durationText`).
    pub(super) fn duration(self, ms: f64) -> String {
        let seconds = (ms / 1000.0).round().max(0.0) as u64;
        let [s, min, h] = match self {
            Self::English => [" s", " min", " h"],
            Self::Simplified => [" 秒", " 分", " 小时"],
            Self::Traditional => [" 秒", " 分", " 小時"],
        };
        if seconds < 60 {
            return format!("{seconds}{s}");
        }
        let minutes = seconds / 60;
        if minutes < 10 && seconds % 60 > 0 {
            return format!("{minutes}{min} {}{s}", seconds % 60);
        }
        if minutes < 60 {
            return format!("{minutes}{min}");
        }
        match minutes % 60 {
            0 => format!("{}{h}", minutes / 60),
            rest => format!("{}{h} {rest}{min}", minutes / 60),
        }
    }

    /// A count in the language's short form, at most one decimal: "12.3K",
    /// "1.2万", "1.2萬" (`Intl.NumberFormat` compact notation).
    pub(super) fn compact(self, n: u64) -> String {
        let units: &[(f64, &str)] = match self {
            Self::English => &[(1e3, "K"), (1e6, "M"), (1e9, "B"), (1e12, "T")],
            Self::Simplified => &[(1e4, "万"), (1e8, "亿"), (1e12, "万亿")],
            Self::Traditional => &[(1e4, "萬"), (1e8, "億"), (1e12, "兆")],
        };
        let value = n as f64;
        let Some(mut at) = units.iter().rposition(|(size, _)| value >= *size) else {
            return n.to_string();
        };
        let mut shown = (value / units[at].0 * 10.0).round() / 10.0;
        // 999,960 rounds to "1000K"; the window writes "1M".
        if at + 1 < units.len() && shown * units[at].0 >= units[at + 1].0 {
            at += 1;
            shown = (value / units[at].0 * 10.0).round() / 10.0;
        }
        format!("{}{}", decimals(shown, 1), units[at].1)
    }

    /// "820 B", "14.2 KB", "3.05 MB" (the window's `bytes`).
    pub(super) fn bytes(self, n: u64) -> String {
        let units = ["B", "KB", "MB", "GB", "TB"];
        let mut size = n as f64;
        let mut unit = 0;
        while size >= 1024.0 && unit < units.len() - 1 {
            size /= 1024.0;
            unit += 1;
        }
        let digits = if size >= 100.0 || unit == 0 {
            0
        } else if size >= 10.0 {
            1
        } else {
            2
        };
        format!("{} {}", decimals(size, digits), units[unit])
    }

    /// A start date with its time: "November 13, 2026 at 2:32 PM",
    /// "2026年11月13日 14:32" (`dateStyle: long, timeStyle: short`).
    pub(super) fn date_time(self, zone: &Zone, ms: i64) -> Option<String> {
        let at = zone.wall(ms)?;
        Some(match self {
            Self::English => format!(
                "{} {}, {} at {}",
                MONTHS[at.month0() as usize],
                at.day(),
                at.year(),
                self.clock(at)
            ),
            _ => format!("{}年{}月{}日 {}", at.year(), at.month(), at.day(), self.clock(at)),
        })
    }
    /// "2:32 PM", "14:32": the language's own clock, as the window writes it
    /// when the computer doesn't ask for the other one.
    pub(super) fn time(self, zone: &Zone, ms: i64) -> Option<String> {
        zone.wall(ms).map(|at| self.clock(at))
    }
    fn clock(self, at: NaiveDateTime) -> String {
        match self {
            Self::English => {
                let hour = match at.hour() % 12 {
                    0 => 12,
                    h => h,
                };
                let half = if at.hour() < 12 { "AM" } else { "PM" };
                format!("{hour}:{:02} {half}", at.minute())
            }
            // The spec writes Chinese times on a 24-hour clock (`agent-history.md` §4.1).
            _ => format!("{:02}:{:02}", at.hour(), at.minute()),
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "1,234,567": every language here groups by thousands with a comma.
pub(super) fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// At most `digits` decimals, no trailing zeros, the integer part grouped.
fn decimals(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    let text =
        if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    match text.split_once('.') {
        Some((whole, part)) => format!("{}.{part}", group(whole.parse().unwrap_or(0))),
        None => group(text.parse().unwrap_or(0)),
    }
}

/// The zone times are written in: the one the window names, else this
/// computer's, which is where the reader shows them.
pub(super) enum Zone {
    Local,
    Named(chrono_tz::Tz),
}
impl Zone {
    /// A zone this build's tz data doesn't know (a name newer than it) is the
    /// computer's zone: the times are the reader's either way, and an export
    /// must not fail over how its times are labelled.
    pub(super) fn parse(name: Option<&str>) -> Self {
        name.and_then(|name| name.parse().ok()).map_or(Self::Local, Self::Named)
    }
    fn wall(&self, ms: i64) -> Option<NaiveDateTime> {
        fn local<Z: TimeZone>(at: Option<DateTime<Z>>) -> Option<NaiveDateTime> {
            at.map(|at| at.naive_local())
        }
        match self {
            Self::Local => local(chrono::Local.timestamp_millis_opt(ms).single()),
            Self::Named(tz) => local(tz.timestamp_millis_opt(ms).single()),
        }
    }
}
