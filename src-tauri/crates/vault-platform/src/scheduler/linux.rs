//! Linux systemd schedule preview owner.
//!
//! ## Responsibilities
//! - Generate manual-review systemd user service/timer artifacts.
//! - Keep Linux schedule setup explicit because v1 does not auto-install timers.
//!
//! ## Not responsible for
//! - Running `systemctl`.
//! - Detecting installed Linux timers.
//!
//! ## Dependencies
//! - `ScheduleParameters` from the scheduler facade.
//! - `vault_core` schedule DTOs for generated artifacts and typed manual steps.
//!
//! ## Performance notes
//! - Pure string generation only; no filesystem or process work.

use anyhow::Result;
use std::path::Path;
use vault_core::models::{GeneratedFile, ScheduleManualStep, SchedulePlan};

use super::{ScheduleParameters, format_interval_label, interval_minutes_from_hours};

/// Uses the same calendar grid as the worker's half-wake allowance, so a shorter Linux grid
/// does not make a backup run a whole wake early.
pub(super) fn linux_schedule_plan(
    label: &str,
    executable_path: &Path,
    worker_args: &[String],
    params: &ScheduleParameters,
    appimage: bool,
) -> Result<SchedulePlan> {
    let check_interval_minutes = interval_minutes_from_hours(params.check_interval_hours);
    let (on_calendar, wake_interval_minutes) = linux_on_calendar(check_interval_minutes);
    let wake_interval_label = format_interval_label(wake_interval_minutes);
    let program = executable_path.display().to_string();
    // An AppImage can live in a user-named folder. Quote its ExecStart word and
    // escape systemd's specifier and variable expansion independently of quoting.
    let program = if appimage {
        let literal = program
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
            .replace('$', "$$");
        format!("\"{literal}\"")
    } else {
        program
    };
    let service = format!(
        "[Unit]\nDescription=PathKeep backup worker\n\n[Service]\nType=oneshot\nExecStart={} {}\n",
        program,
        worker_args[1..].join(" ")
    );
    let timer = format!(
        "[Unit]\nDescription=PathKeep periodic backup\n\n[Timer]\nOnCalendar={on_calendar}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
    );
    Ok(SchedulePlan {
        platform: "linux".to_string(),
        wake_interval_seconds: wake_interval_minutes * 60,
        label: label.to_string(),
        executable_path: executable_path.display().to_string(),
        generated_files: vec![
            GeneratedFile {
                relative_path: format!("systemd/{label}.service"),
                absolute_path: None,
                purpose: "User service entry for the worker mode".to_string(),
                contents: service.clone(),
            },
            GeneratedFile {
                relative_path: format!("systemd/{label}.timer"),
                absolute_path: None,
                purpose: format!(
                    "Persistent user timer that wakes every {wake_interval_label}; the worker skips until the configured backup interval is due."
                ),
                contents: timer.clone(),
            },
        ],
        manual_steps: vec![
            "Copy the files to ~/.config/systemd/user/.".to_string(),
            "Run `systemctl --user daemon-reload`.".to_string(),
            format!("Run `systemctl --user enable --now {label}.timer`."),
            format!(
                "Run `systemctl --user list-timers {label}.timer` to verify the next scheduled run."
            ),
        ],
        manual_step_details: vec![
            ScheduleManualStep {
                id: "linux-copy-service".to_string(),
                title_key: "schedule.manualLinuxCopyServiceTitle".to_string(),
                summary_key: "schedule.manualLinuxCopyServiceSummary".to_string(),
                why_key: "schedule.manualLinuxCopyServiceWhy".to_string(),
                command: None,
                file_path: Some(format!("~/.config/systemd/user/{label}.service")),
                file_contents: Some(service),
                directory_path: Some("~/.config/systemd/user".to_string()),
                can_auto_run: false,
                can_verify: true,
            },
            ScheduleManualStep {
                id: "linux-copy-timer".to_string(),
                title_key: "schedule.manualLinuxCopyTimerTitle".to_string(),
                summary_key: "schedule.manualLinuxCopyTimerSummary".to_string(),
                why_key: "schedule.manualLinuxCopyTimerWhy".to_string(),
                command: None,
                file_path: Some(format!("~/.config/systemd/user/{label}.timer")),
                file_contents: Some(timer),
                directory_path: Some("~/.config/systemd/user".to_string()),
                can_auto_run: false,
                can_verify: true,
            },
            ScheduleManualStep {
                id: "linux-enable-timer".to_string(),
                title_key: "schedule.manualLinuxEnableTitle".to_string(),
                summary_key: "schedule.manualLinuxEnableSummary".to_string(),
                why_key: "schedule.manualLinuxEnableWhy".to_string(),
                command: Some(vec![
                    "systemctl".to_string(),
                    "--user".to_string(),
                    "enable".to_string(),
                    "--now".to_string(),
                    format!("{label}.timer"),
                ]),
                file_path: None,
                file_contents: None,
                directory_path: None,
                can_auto_run: false,
                can_verify: true,
            },
        ],
        apply_commands: Vec::new(),
        rollback_commands: vec![vec![
            "systemctl".to_string(),
            "--user".to_string(),
            "disable".to_string(),
            "--now".to_string(),
            format!("{label}.timer"),
        ]],
        apply_supported: false,
    })
}

/// Calendar expression and its actual spacing. Both the plan and due-only timing use this.
pub(super) fn linux_on_calendar(minutes: u64) -> (String, u64) {
    if minutes % 60 == 0 {
        let hours = minutes / 60;
        if hours == 1 {
            return ("*-*-* *:00:00".to_string(), 60);
        }
        if hours <= 24 && 24 % hours == 0 {
            return (format!("*-*-* 00/{hours}:00:00"), minutes);
        }
    }

    let minute_step = gcd(minutes, 60).max(1);
    if minute_step == 1 {
        ("*-*-* *:*:00".to_string(), 1)
    } else {
        (format!("*-*-* *:00/{minute_step}:00"), minute_step)
    }
}

fn gcd(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}
