// SPDX-License-Identifier: AGPL-3.0-only
//! Bounded explicit W × hours arithmetic, not a free-form expression evaluator.
//! Only used alongside the reviewed power documents; no medical dosing.

/// Nominal lithium cell voltage that converts a power bank's mAh rating to Wh.
const CELL_VOLTS: f64 = 3.7;

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    W,
    Wh,
    Hours,
    MilliampHours,
}

/// The kit's own arithmetic for a question that states loads and hours,
/// e.g. "a 10 W lamp for 5 hours from a 20000 mAh power bank".
pub fn calculate(question: &str) -> Option<String> {
    let q = question.to_lowercase();
    let words = crate::text::words(&q);
    if [
        "dose",
        "doses",
        "dosage",
        "mg",
        "ml",
        "medicine",
        "medication",
    ]
    .iter()
    .any(|w| words.iter().any(|x| x == w))
        || q.contains('~')
        || q.contains('∼')
    {
        return None;
    }
    let tokens = tokens(&q)?;
    let capacity = |t: &(f64, Unit, usize)| match t.1 {
        Unit::Wh => Some((t.0, format!("{} Wh", t.0))),
        Unit::MilliampHours => {
            let wh = t.0 * CELL_VOLTS / 1000.0;
            Some((
                wh,
                format!(
                    "{} mAh × {CELL_VOLTS} V ÷ 1000 = {} Wh (rated at the {CELL_VOLTS} V cell voltage)",
                    t.0,
                    round(wh)
                ),
            ))
        }
        _ => None,
    };
    let mut loads = vec![];
    let mut store = None;
    let mut n = 0;
    while n < tokens.len() {
        match tokens[n].1 {
            Unit::W => match tokens.get(n + 1) {
                Some(next) if next.1 == Unit::Hours => {
                    if next.0 > 24.0 || next.2 - tokens[n].2 > 40 {
                        return None;
                    }
                    loads.push((tokens[n].0, next.0));
                    n += 2;
                }
                // "How long will a 40 W load run from 400 Wh?"
                _ if tokens.len() == 2 && loads.is_empty() => {
                    let other = capacity(&tokens[1 - n])?;
                    let asks_time = q.contains("how long") || q.contains("how many hours");
                    if !asks_time {
                        return None;
                    }
                    let w = tokens[n].0;
                    return Some(format!(
                        "{HEADER}\nStored energy: {}.\n{} Wh ÷ {w} W = about {:.2} hours of run time on paper.\n{ASSUMPTIONS}",
                        other.1,
                        round(other.0),
                        other.0 / w
                    ));
                }
                _ => return None,
            },
            Unit::Wh | Unit::MilliampHours => {
                if store.is_some() {
                    return None;
                }
                store = capacity(&tokens[n]);
                n += 1;
            }
            Unit::Hours => return None,
        }
    }
    if loads.is_empty() || loads.len() > 10 {
        return None;
    }
    let total: f64 = loads.iter().map(|(w, h)| w * h).sum();
    let mut out = format!("{HEADER}\n");
    for (w, h) in &loads {
        out.push_str(&format!("{w} W × {h} hours = {} Wh\n", round(w * h)));
    }
    out.push_str(&format!("Total: {} Wh.\n", round(total)));
    if let Some((wh, line)) = store {
        out.push_str(&format!("Stored energy: {line}.\n"));
        out.push_str(&format!(
            "{} Wh ÷ {} Wh = {:.2} times the total on paper ({}).\n",
            round(wh),
            round(total),
            wh / total,
            if wh >= total {
                "enough on paper"
            } else {
                "not enough on paper"
            }
        ));
    }
    out.push_str(ASSUMPTIONS);
    Some(out)
}

const HEADER: &str =
    "Calculated by the kit, not by AI · uses the values you gave, not a measurement";
const ASSUMPTIONS: &str = "Assumes each load is steady and nothing else is connected. Real output is lower than the rating because of conversion losses, age and cold, so keep a reserve and test it. This does not tell you how long a medical device will keep someone alive.";

fn round(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    format!("{r}")
}

/// Numbers with a unit: W, Wh, kWh, mAh, hours. Anything else with a
/// number in it (negative values, mW, kW loads, minutes) is refused.
fn tokens(q: &str) -> Option<Vec<(f64, Unit, usize)>> {
    let chars: Vec<char> = q.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',') {
            i += 1;
        }
        if start > 0
            && (['-', '−', '–'].contains(&chars[start - 1])
                || chars[start - 1].is_ascii_alphanumeric())
        {
            return None;
        }
        let token: String = chars[start..i].iter().collect();
        let token = token.trim_end_matches(['.', ',']);
        // A comma is a thousands mark only before exactly three digits; a dot
        // before exactly three digits may be one too ("20.000"): not guessed.
        let groups_after = |sep: char| {
            token
                .split(sep)
                .skip(1)
                .map(|g| g.split(['.', ',']).next().unwrap_or("").len())
        };
        if groups_after(',').any(|n| n != 3)
            || (token.contains(',') && token.contains('.'))
            || (!token.starts_with("0.") && groups_after('.').any(|n| n == 3))
        {
            return None;
        }
        let number = token.replace(',', "").parse::<f64>().ok()?;
        if !number.is_finite() || number <= 0.0 || number > 100000.0 {
            return None;
        }
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '-') {
            i += 1;
        }
        let word: String = chars[i..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        let (unit, value) = match word.as_str() {
            "w" | "watt" | "watts" => (Unit::W, number),
            "wh" => (Unit::Wh, number),
            "kwh" => (Unit::Wh, number * 1000.0),
            "mah" => (Unit::MilliampHours, number),
            "h" | "hr" | "hrs" | "hour" | "hours" => (Unit::Hours, number),
            _ => return None,
        };
        out.push((value, unit, start));
        i += word.len();
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn english_power_budget() {
        let s = calculate("a 10 W lamp for 5 hours from a 20000 mAh power bank").unwrap();
        assert!(s.contains("10 W × 5 hours = 50 Wh"), "{s}");
        assert!(s.contains("20000 mAh × 3.7 V ÷ 1000 = 74 Wh"), "{s}");
        assert!(
            s.contains("1.48 times") && s.contains("enough on paper"),
            "{s}"
        );
    }
    #[test]
    fn several_loads_and_run_time() {
        let s = calculate(
            "A 5 W light for 4 hours, a 2 W radio for 6 hours and a 25 W laptop for 2 hours: is a 120 Wh battery enough?",
        )
        .unwrap();
        assert!(s.contains("Total: 82 Wh."), "{s}");
        assert!(s.contains("1.46 times"), "{s}");
        assert!(
            calculate("How long will a 40 W fridge run from a 400 Wh battery?")
                .unwrap()
                .contains("10.00 hours")
        );
        assert!(
            calculate("How long will a 500 W heater run from a 1 kWh battery?")
                .unwrap()
                .contains("2.00 hours")
        );
    }
    #[test]
    fn refuses_what_it_cannot_calculate() {
        for q in [
            "5 mg every 4 hours",
            "a 5 W lamp for 25 hours",
            "a -5 W lamp for 4 hours",
            "a 5 W lamp for 4 minutes",
            "a 2 kW heater for 3 hours",
            "a 5 W lamp for 4 hours from 100 Wh and 200 Wh",
            "a 40 W fridge with a 400 Wh battery",
            "how much water do I need",
            // Decimal comma or dot as a thousands mark: ambiguous, not guessed.
            "a 300 W fridge for 6 hours from a 1,5 kWh battery",
            "a 10 W lamp for 5 hours from a 20.000 mAh power bank",
        ] {
            assert!(calculate(q).is_none(), "{q}");
        }
        let s = calculate("a 300 W fridge for 6 hours from a 2,000 Wh battery").unwrap();
        assert!(s.contains("2000 Wh"), "{s}");
        let s = calculate("a 10 W lamp for 2.5 hours, then a 20000 mAh power bank").unwrap();
        assert!(s.contains("25 Wh"), "{s}");
    }
}
