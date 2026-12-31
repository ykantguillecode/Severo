//! A pasted table: time in hours first, then one column per series.

pub use crate::qpcr::Rejected;

#[derive(Default, Debug)]
pub struct Pasted {
    /// Series name and its (hours, value) pairs, in column order.
    pub series: Vec<(String, Vec<(f64, f64)>)>,
    pub rejected: Vec<Rejected>,
}

/// Separator: tab, else `;`, else `,`. Decimal commas are accepted unless `,`
/// is the separator. A first line that does not start with a number names the
/// series; repeated names and repeated times are replicates.
pub fn parse(text: &str) -> Pasted {
    let sep = ['\t', ';']
        .into_iter()
        .find(|s| text.contains(*s))
        .unwrap_or(',');
    let number = |cell: &str| {
        let cell = if sep == ',' {
            cell.to_string()
        } else {
            cell.replace(',', ".")
        };
        cell.parse::<f64>().ok().filter(|v| v.is_finite())
    };
    let mut out = Pasted::default();
    let mut names: Vec<String> = Vec::new();
    let mut first = true;
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line
            .split(sep)
            .map(|c| c.trim().trim_matches('"').trim())
            .collect();
        let header = first && number(cells[0]).is_none();
        first = false;
        if header {
            names = cells[1..].iter().map(|c| (*c).to_owned()).collect();
            continue;
        }
        let mut reject = |reason: String| {
            out.rejected.push(Rejected {
                line: i + 1,
                text: line.to_owned(),
                reason,
            });
        };
        let Some(time) = number(cells[0]) else {
            reject(format!("'{}' is not a time in hours", cells[0]));
            continue;
        };
        if cells.len() < 2 {
            reject("no value column".to_owned());
            continue;
        }
        // A row with any bad value is rejected whole, so fixing and pasting
        // it again duplicates nothing.
        if let Some(bad) = cells[1..]
            .iter()
            .find(|c| !c.is_empty() && number(c).is_none())
        {
            reject(format!("'{bad}' is not a number"));
            continue;
        }
        for (column, cell) in cells[1..].iter().enumerate() {
            let Some(value) = number(cell) else { continue };
            let name = names
                .get(column)
                .filter(|n| !n.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Series {}", column + 1));
            match out.series.iter_mut().find(|s| s.0 == name) {
                Some(series) => series.1.push((time, value)),
                None => out.series.push((name, vec![(time, value)])),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_commas_replicates_and_bad_lines() {
        let p = parse("Time;Ctrl;Ctrl;Drug\n0;1,5;1,7;1,6\n24,5;3,0;;2,0\nx;1;1;1\n48;a;1;1\n");
        assert_eq!(p.series.len(), 2);
        assert_eq!(p.series[0].1, [(0.0, 1.5), (0.0, 1.7), (24.5, 3.0)]);
        assert_eq!(p.series[1].1, [(0.0, 1.6), (24.5, 2.0)]);
        assert_eq!(
            p.rejected.iter().map(|r| r.line).collect::<Vec<_>>(),
            [4, 5]
        );
        let commas = parse("0,1.5\n24,3");
        assert_eq!(commas.series[0].0, "Series 1");
        assert_eq!(commas.series[0].1, [(0.0, 1.5), (24.0, 3.0)]);
    }
}
