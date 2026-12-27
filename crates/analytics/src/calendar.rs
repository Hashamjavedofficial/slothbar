//! Local calendar periods as exact UTC ranges.

use jiff::civil::{Date, Weekday as CivilWeekday, date};
use jiff::tz::{TimeZone, TimeZoneDatabase};
use jiff::{Timestamp, ToSpan};
use serde::Serialize;
use slothbar_core::usage::{Cycle, UsageSettings, Weekday};

use crate::TimeRange;

/// The supported years. Outside them, calendar arithmetic could overflow.
const FIRST_DAY: Date = date(1900, 1, 1);
const LAST_DAY: Date = date(9000, 1, 1);

/// One occurrence of a [`Cycle`], or any run of whole local days.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Period {
    /// The exact range in UTC.
    pub range: TimeRange,
    /// The first local day.
    pub first_day: Date,
    /// The local day after the last one.
    pub end_day: Date,
}

impl Period {
    /// The last local day in the period.
    #[must_use]
    pub fn last_day(&self) -> Date {
        self.end_day.saturating_sub(1.day())
    }
}

/// Converts between moments and local calendar periods.
#[derive(Clone, Debug)]
pub struct Calendar {
    zone: TimeZone,
    week_start: CivilWeekday,
}

impl Calendar {
    /// Creates a calendar.
    #[must_use]
    pub const fn new(zone: TimeZone, week_start: Weekday) -> Self {
        let week_start = match week_start {
            Weekday::Monday => CivilWeekday::Monday,
            Weekday::Tuesday => CivilWeekday::Tuesday,
            Weekday::Wednesday => CivilWeekday::Wednesday,
            Weekday::Thursday => CivilWeekday::Thursday,
            Weekday::Friday => CivilWeekday::Friday,
            Weekday::Saturday => CivilWeekday::Saturday,
            Weekday::Sunday => CivilWeekday::Sunday,
        };
        Self { zone, week_start }
    }

    /// The calendar for `settings`, where `system` is the computer's zone.
    ///
    /// Zones come from data built into SlothBar, so every system uses the same rules. The second
    /// value explains a zone name that does not exist. The system's zone is used instead.
    #[must_use]
    pub fn from_settings(settings: &UsageSettings, system: TimeZone) -> (Self, Option<String>) {
        let (zone, problem) = match &settings.time_zone {
            None => (system, None),
            Some(name) => match TimeZoneDatabase::bundled().get(name) {
                Ok(zone) => (zone, None),
                Err(_) => (
                    system,
                    Some(format!(
                        "The time zone \"{name}\" is not known, so the computer's is used."
                    )),
                ),
            },
        };
        (Self::new(zone, settings.week_start), problem)
    }

    /// The time zone's IANA name, or its offset from UTC if it has none.
    #[must_use]
    pub fn zone_name(&self) -> String {
        self.zone.iana_name().map_or_else(
            || {
                self.zone
                    .to_fixed_offset()
                    .map_or_else(|_| "Local time".to_owned(), |offset| format!("UTC{offset}"))
            },
            str::to_owned,
        )
    }

    /// The local date and time of `unix_millis` with its offset, such as
    /// `2027-01-31T00:00:00+05:00`.
    #[must_use]
    pub fn local_text(&self, unix_millis: i64) -> String {
        timestamp(unix_millis)
            .to_zoned_datetime(self.zone.clone())
            .strftime("%Y-%m-%dT%H:%M:%S%:z")
            .to_string()
    }

    /// The local day that contains `unix_millis`.
    #[must_use]
    pub fn day_of(&self, unix_millis: i64) -> Date {
        timestamp(unix_millis)
            .to_zoned_datetime(self.zone.clone())
            .date()
            .clamp(FIRST_DAY, LAST_DAY)
    }

    /// The first moment of a local day. That is not always midnight: some zones skip it when
    /// clocks change.
    #[must_use]
    pub fn start_of(&self, day: Date) -> i64 {
        day.clamp(FIRST_DAY, LAST_DAY)
            .to_zoned_datetime(self.zone.clone())
            .map_or(i64::MAX, |start| start.timestamp().as_millisecond())
    }

    /// The occurrence of `cycle` that contains `unix_millis`.
    #[must_use]
    pub fn period(&self, cycle: &Cycle, unix_millis: i64) -> Period {
        let first = self.first_day(cycle, self.day_of(unix_millis));
        let period = self.period_from(cycle, first);
        // Where clocks go back across midnight, a few minutes carry the previous day's date after
        // the new day has begun. Time order decides, so that periods never overlap.
        if unix_millis >= period.range.end() && period.end_day < LAST_DAY {
            self.period_from(cycle, period.end_day)
        } else {
            period
        }
    }

    /// The occurrence after `period`.
    #[must_use]
    pub fn next(&self, cycle: &Cycle, period: &Period) -> Period {
        self.period_from(cycle, period.end_day)
    }

    /// The occurrence before `period`.
    #[must_use]
    pub fn previous(&self, cycle: &Cycle, period: &Period) -> Period {
        let before = period.first_day.saturating_sub(1.day());
        self.period_from(cycle, self.first_day(cycle, before))
    }

    /// Whole local days from `first_day` up to and including `last_day`, or `None` if reversed.
    #[must_use]
    pub fn days(&self, first_day: Date, last_day: Date) -> Option<Period> {
        let end_day = last_day.saturating_add(1.day());
        TimeRange::new(self.start_of(first_day), self.start_of(end_day)).map(|range| Period {
            range,
            first_day,
            end_day,
        })
    }

    /// Splits `period` at every boundary of `cycle`. The parts cover it exactly.
    #[must_use]
    pub fn split(&self, period: &Period, cycle: &Cycle) -> Vec<Period> {
        let mut parts = Vec::new();
        let mut first_day = period.first_day;
        while first_day < period.end_day {
            let end_day = self.end_day(cycle, first_day).min(period.end_day);
            // A zone can skip a whole day, which leaves nothing between the boundaries.
            if let Some(range) = TimeRange::new(self.start_of(first_day), self.start_of(end_day)) {
                parts.push(Period {
                    range,
                    first_day,
                    end_day,
                });
            }
            first_day = end_day;
        }
        parts
    }

    /// The number of local days left in `period`, counting the one that contains `now`.
    #[must_use]
    pub fn days_left(&self, period: &Period, now: i64) -> u32 {
        let today = self.day_of(now).max(period.first_day);
        days_between(today, period.end_day)
    }

    fn period_from(&self, cycle: &Cycle, first_day: Date) -> Period {
        let mut end_day = self.end_day(cycle, first_day);
        loop {
            if let Some(range) = TimeRange::new(self.start_of(first_day), self.start_of(end_day)) {
                return Period {
                    range,
                    first_day,
                    end_day,
                };
            }
            if end_day >= LAST_DAY {
                let range = TimeRange {
                    start: self.start_of(first_day),
                    end: i64::MAX,
                };
                return Period {
                    range,
                    first_day,
                    end_day,
                };
            }
            // The local calendar skipped this whole period, so it joins the next one.
            end_day = self.end_day(cycle, end_day);
        }
    }

    /// The first day of the occurrence that contains `day`.
    fn first_day(&self, cycle: &Cycle, day: Date) -> Date {
        match *cycle {
            Cycle::Day => day,
            Cycle::Week => {
                let into = i64::from(self.week_start.until(day.weekday()));
                day.saturating_sub(into.days())
            }
            Cycle::Month { day: renewal } => {
                let this_month = clamped(day, renewal);
                if day >= this_month {
                    this_month
                } else {
                    clamped(day.first_of_month().saturating_sub(1.day()), renewal)
                }
            }
            Cycle::Year => day.first_of_year(),
            Cycle::Days { count, from } => {
                let count = i64::from(count.max(1));
                let from = from.clamp(FIRST_DAY, LAST_DAY);
                let passed = signed_days(from, day);
                day.saturating_sub(passed.rem_euclid(count).days())
            }
        }
        .clamp(FIRST_DAY, LAST_DAY)
    }

    /// The first day after the occurrence that contains `day`.
    fn end_day(&self, cycle: &Cycle, day: Date) -> Date {
        let first = self.first_day(cycle, day);
        match *cycle {
            Cycle::Day => first.saturating_add(1.day()),
            Cycle::Week => first.saturating_add(7.days()),
            Cycle::Month { day: renewal } => {
                clamped(first.last_of_month().saturating_add(1.day()), renewal)
            }
            Cycle::Year => first.saturating_add(1.year()),
            Cycle::Days { count, .. } => first.saturating_add(i64::from(count.max(1)).days()),
        }
        .min(LAST_DAY)
    }
}

/// The renewal day in the month of `day`, or that month's last day if it is shorter.
fn clamped(day: Date, renewal: u8) -> Date {
    let renewal = i8::try_from(renewal).unwrap_or(i8::MAX);
    date(
        day.year(),
        day.month(),
        renewal.clamp(1, day.days_in_month()),
    )
}

fn signed_days(from: Date, to: Date) -> i64 {
    from.duration_until(to).as_hours() / 24
}

fn days_between(from: Date, to: Date) -> u32 {
    u32::try_from(signed_days(from, to)).unwrap_or(0)
}

fn timestamp(unix_millis: i64) -> Timestamp {
    Timestamp::from_millisecond(unix_millis).unwrap_or(if unix_millis < 0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const HOUR: i64 = 3_600_000;

    fn calendar(zone: &str) -> Calendar {
        let zone = TimeZoneDatabase::bundled().get(zone).expect("exists");
        Calendar::new(zone, Weekday::Monday)
    }

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().expect("valid").as_millisecond()
    }

    #[test]
    fn a_plan_that_renews_on_the_31st_follows_short_months() {
        let calendar = calendar("Asia/Tashkent");
        let cycle = Cycle::Month { day: 31 };
        let mut period = calendar.period(&cycle, at("2027-01-31T12:00:00Z"));
        let mut starts = Vec::new();
        for _ in 0..5 {
            starts.push(period.first_day);
            period = calendar.next(&cycle, &period);
        }
        assert_eq!(
            starts,
            [
                date(2027, 1, 31),
                date(2027, 2, 28),
                date(2027, 3, 31),
                date(2027, 4, 30),
                date(2027, 5, 31),
            ]
        );
        assert_eq!(
            calendar.previous(&cycle, &period).first_day,
            date(2027, 5, 31)
        );
        let leap = calendar.period(&cycle, at("2028-02-29T12:00:00Z"));
        assert_eq!(leap.first_day, date(2028, 2, 29));
        assert_eq!(leap.last_day(), date(2028, 3, 30));
    }

    #[test]
    fn days_change_length_with_the_clocks() {
        let calendar = calendar("America/New_York");
        for (day, hours) in [
            ("2027-03-14T12:00:00Z", 23),
            ("2027-11-07T12:00:00Z", 25),
            ("2027-06-01T12:00:00Z", 24),
        ] {
            let range = calendar.period(&Cycle::Day, at(day)).range;
            assert_eq!(range.end() - range.start(), hours * HOUR, "{day}");
        }
    }

    #[test]
    fn a_day_without_midnight_starts_at_its_first_moment() {
        // Cairo moved from 00:00 to 01:00 on 26 April 2024.
        let calendar = calendar("Africa/Cairo");
        let day = calendar.period(&Cycle::Day, at("2024-04-26T12:00:00Z"));
        assert_eq!(
            calendar.local_text(day.range.start()),
            "2024-04-26T01:00:00+03:00"
        );
    }

    #[test]
    fn weeks_start_on_the_chosen_day() {
        let zone = TimeZone::UTC;
        let now = at("2027-01-06T00:00:00Z"); // A Wednesday.
        for (start, first) in [
            (Weekday::Sunday, 3),
            (Weekday::Monday, 4),
            (Weekday::Thursday, 31),
        ] {
            let calendar = Calendar::new(zone.clone(), start);
            assert_eq!(calendar.period(&Cycle::Week, now).first_day.day(), first);
        }
    }

    #[test]
    fn prepaid_periods_repeat_in_both_directions() {
        let calendar = calendar("UTC");
        let cycle = Cycle::Days {
            count: 28,
            from: date(2027, 1, 15),
        };
        let period = calendar.period(&cycle, at("2027-02-12T00:00:00Z"));
        assert_eq!(period.first_day, date(2027, 2, 12));
        let earlier = calendar.period(&cycle, at("2027-01-14T23:59:59Z"));
        assert_eq!(earlier.first_day, date(2026, 12, 18));
        assert_eq!(earlier.end_day, date(2027, 1, 15));
    }

    #[test]
    fn an_unknown_zone_is_reported() {
        let settings = UsageSettings {
            time_zone: Some("Mars/Olympus".to_owned()),
            ..UsageSettings::default()
        };
        let (calendar, problem) = Calendar::from_settings(&settings, TimeZone::UTC);
        assert_eq!(calendar.zone_name(), "UTC");
        assert!(problem.expect("explains").contains("Mars/Olympus"));
    }

    #[test]
    fn days_left_counts_today() {
        let calendar = calendar("Asia/Tashkent");
        let month = calendar.period(&Cycle::Month { day: 1 }, at("2027-01-31T18:59:59Z"));
        assert_eq!(calendar.days_left(&month, at("2027-01-31T18:59:59Z")), 1);
        assert_eq!(calendar.days_left(&month, month.range.start()), 31);
    }

    fn cycles() -> impl Strategy<Value = Cycle> {
        prop_oneof![
            Just(Cycle::Day),
            Just(Cycle::Week),
            Just(Cycle::Year),
            (0_u8..=40).prop_map(|day| Cycle::Month { day }),
            (0_u16..400, -20_000_i64..40_000).prop_map(|(count, offset)| Cycle::Days {
                count,
                from: date(2000, 1, 1).saturating_add(offset.days()),
            }),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2_000))]

        /// Every moment belongs to exactly one period, in every zone in the database.
        #[test]
        fn periods_tile_time(
            zone in 0_usize..10_000,
            // 1970 to 2100.
            now in 0_i64..4_102_444_800_000,
            cycle in cycles(),
        ) {
            let database = TimeZoneDatabase::bundled();
            let names: Vec<_> = database.available().collect();
            let calendar = calendar(names[zone % names.len()].as_str());
            let period = calendar.period(&cycle, now);
            prop_assert!(period.range.contains(now));
            let next = calendar.next(&cycle, &period);
            prop_assert_eq!(period.range.end(), next.range.start());
            let same = calendar.period(&cycle, period.range.start());
            prop_assert_eq!(same.range, period.range);

            let days = calendar.split(&period, &Cycle::Day);
            prop_assert_eq!(days[0].range.start(), period.range.start());
            prop_assert_eq!(days[days.len() - 1].range.end(), period.range.end());
            for pair in days.windows(2) {
                prop_assert_eq!(pair[0].range.end(), pair[1].range.start());
            }
        }
    }
}
