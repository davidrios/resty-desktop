//! The schedule editor's Simple mode (`src/lib/cron.ts`).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Frequency {
    Hourly,
    Daily,
    Weekly,
    Monthly,
}

impl Frequency {
    pub const ALL: [Frequency; 4] = [Frequency::Hourly, Frequency::Daily, Frequency::Weekly, Frequency::Monthly];

    pub fn label(self) -> &'static str {
        match self {
            Frequency::Hourly => "Hourly",
            Frequency::Daily => "Daily",
            Frequency::Weekly => "Weekly",
            Frequency::Monthly => "Monthly",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Simple {
    pub frequency: Frequency,
    pub hour: u32,
    pub minute: u32,
    /// 0 is Sunday.
    pub day_of_week: u32,
    pub day_of_month: u32,
}

impl Default for Simple {
    fn default() -> Simple {
        Simple { frequency: Frequency::Daily, hour: 2, minute: 0, day_of_week: 1, day_of_month: 1 }
    }
}

/// The Simple form's fields for `expr`, or `None` if they can't say it: steps, lists, ranges,
/// names and a restricted month would otherwise be silently rewritten by the next edit.
pub fn parse(expr: &str) -> Option<Simple> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    let [minute, hour, day_of_month, "*", day_of_week] = parts[..] else { return None };
    let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok()).flatten();
    let simple = Simple { minute: number(minute)?, ..Simple::default() };
    if (hour, day_of_month, day_of_week) == ("*", "*", "*") {
        return Some(Simple { frequency: Frequency::Hourly, ..simple });
    }
    let simple = Simple { hour: number(hour)?, ..simple };
    match (day_of_month, day_of_week) {
        ("*", "*") => Some(Simple { frequency: Frequency::Daily, ..simple }),
        ("*", day) => Some(Simple { frequency: Frequency::Weekly, day_of_week: number(day)?, ..simple }),
        (day, "*") => Some(Simple { frequency: Frequency::Monthly, day_of_month: number(day)?, ..simple }),
        _ => None,
    }
}

pub fn build(s: &Simple) -> String {
    let Simple { frequency, hour, minute, day_of_week, day_of_month } = *s;
    match frequency {
        Frequency::Hourly => format!("{minute:02} * * * *"),
        Frequency::Daily => format!("{minute:02} {hour:02} * * *"),
        Frequency::Weekly => format!("{minute:02} {hour:02} * * {day_of_week}"),
        Frequency::Monthly => format!("{minute:02} {hour:02} {day_of_month} * *"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_shapes_parse() {
        let base = Simple::default();
        assert_eq!(parse("15 * * * *"), Some(Simple { frequency: Frequency::Hourly, minute: 15, ..base }));
        assert_eq!(parse("30 4 * * *"), Some(Simple { hour: 4, minute: 30, ..base }));
        assert_eq!(
            parse("0 2 * * 5"),
            Some(Simple { frequency: Frequency::Weekly, day_of_week: 5, ..base })
        );
        assert_eq!(
            parse("  0  2 15 * * "),
            Some(Simple { frequency: Frequency::Monthly, day_of_month: 15, ..base })
        );
    }

    #[test]
    fn what_simple_mode_cant_say_is_refused() {
        for expr in [
            "", "0 2 * *", "0 2 * * * *", "*/15 * * * *", "0,30 * * * *", "0 */2 * * *", "0 2 1-5 * *", "0 2 * * 1-5",
            "0 2 * * MON", "0 2 * 6 *", "0 2 1 * 1", "* * * * *", "0 * 1 * *",
        ] {
            assert_eq!(parse(expr), None, "{expr}");
        }
    }

    #[test]
    fn building_pads_and_round_trips() {
        assert_eq!(build(&parse("0 2 * * *").unwrap()), "00 02 * * *");
        for expr in ["05 * * * *", "00 02 * * *", "00 02 * * 5", "00 02 15 * *"] {
            assert_eq!(build(&parse(expr).unwrap()), expr);
        }
    }
}
