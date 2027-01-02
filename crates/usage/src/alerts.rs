use jiff::tz::TimeZone;
use slothbar_analytics::quota::{LimitStatus, PlanStatus};
use slothbar_analytics::usage::Direction;
use slothbar_core::SourceId;
use slothbar_core::units::UnitFormat;
use slothbar_core::usage::DataPlan;
use slothbar_notifications::{Alert, AlertKey};

pub(crate) fn disk_alert(incident: slothbar_storage::DiskIncident) -> Alert {
    use slothbar_storage::DiskCondition;
    let (rule, title, body) = match incident.condition {
        DiskCondition::Temperature => (
            "disk.temperature",
            "Disk temperature warning",
            "A disk is outside its temperature range. Check Disks for details.",
        ),
        DiskCondition::Bad => (
            "disk.bad",
            "Bad disk health",
            "Check Disks and back up your data on another drive now.",
        ),
        DiskCondition::Caution => (
            "disk.caution",
            "Disk health needs attention",
            "Check the findings in Disks and make sure you have a backup.",
        ),
    };
    Alert {
        key: AlertKey {
            rule: rule.into(),
            source: Some(incident.id),
            period_start: incident.since,
            threshold: 1,
        },
        title: title.into(),
        body: body.into(),
    }
}

/// The alerts that `status` has reached, grouped by limit and ordered from the lowest threshold.
///
/// Give each group to [`slothbar_notifications::Dispatcher::dispatch_highest`].
#[must_use]
pub fn plan_alerts(plan: &DataPlan, status: &PlanStatus, units: UnitFormat) -> Vec<Vec<Alert>> {
    // The local start day identifies the period. Its exact moment would change when the user
    // travels to another time zone, and every alert would repeat.
    let period_start = status
        .period
        .first_day
        .to_zoned_datetime(TimeZone::UTC)
        .map_or(0, |start| start.timestamp().as_millisecond());
    let mut thresholds = plan.alert_at.clone();
    thresholds.retain(|threshold| *threshold > 0);
    thresholds.sort_unstable();
    thresholds.dedup();
    status
        .limits
        .iter()
        .filter_map(|limit| {
            let bytes = limit.limit?;
            let alerts: Vec<_> = thresholds
                .iter()
                .filter(|threshold| limit.reached(**threshold))
                .map(|threshold| Alert {
                    key: AlertKey {
                        // A changed limit is a new rule, so the user is told about it again.
                        rule: format!("quota.{}.{bytes}", name(limit.direction)),
                        source: Some(SourceId::new(&plan.id)),
                        period_start,
                        threshold: u32::from(*threshold),
                    },
                    title: title(plan, limit, *threshold),
                    body: body(status, limit, bytes, units),
                })
                .collect();
            (!alerts.is_empty()).then_some(alerts)
        })
        .collect()
}

const fn name(direction: Direction) -> &'static str {
    match direction {
        Direction::Download => "download",
        Direction::Upload => "upload",
        Direction::Combined => "combined",
    }
}

fn title(plan: &DataPlan, limit: &LimitStatus, threshold: u16) -> String {
    let data = match limit.direction {
        Direction::Download => "download data",
        Direction::Upload => "upload data",
        Direction::Combined => "data",
    };
    if threshold >= 100 && limit.remaining() == Some(0) {
        format!("{}: {data} limit reached", plan.name)
    } else {
        format!("{}: {threshold}% of {data} used", plan.name)
    }
}

fn body(status: &PlanStatus, limit: &LimitStatus, bytes: u64, units: UnitFormat) -> String {
    let used = format!(
        "{} of {} used.",
        units.bytes(limit.used),
        units.bytes(bytes)
    );
    let days = match status.days_left {
        0 | 1 => "The plan renews tomorrow.".to_owned(),
        days => format!("The plan renews in {days} days."),
    };
    match limit.daily_allowance {
        Some(allowance) if allowance > 0 && status.days_left > 1 => format!(
            "{used} {days} About {} a day is left.",
            units.bytes(allowance)
        ),
        _ => format!("{used} {days}"),
    }
}
