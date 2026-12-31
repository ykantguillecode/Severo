//! A growth curve as CSV, or as a script that redraws it.

use super::model::{ErrorKind, GrowthCurve, Scale};
use crate::figure;
use crate::lab::Lab;

fn csv_cell(text: &str) -> String {
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// One row per value: series, hours, value.
pub fn csv(curve: &GrowthCurve, lab: &Lab) -> String {
    let mut out = String::from("series,hours,value\n");
    for series in &curve.series {
        for (t, v) in curve.data(series, lab) {
            out.push_str(&format!("{},{t},{v}\n", csv_cell(series.display_name())));
        }
    }
    out
}

/// A string literal that both Python and R read.
fn quoted(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// (series, hours or days, value), normalised as the figure is.
fn rows(curve: &GrowthCurve, lab: &Lab) -> Vec<(String, f64, f64)> {
    let per = if curve.style.days { 24.0 } else { 1.0 };
    curve
        .series
        .iter()
        .flat_map(|series| {
            figure::plotted(curve, series, lab)
                .into_iter()
                .filter(|(_, v)| !curve.style.y_scale.is_log() || *v > 0.0)
                .map(move |(t, v)| (series.display_name().to_owned(), t / per, v))
        })
        .collect()
}

fn colour(c: [u8; 3]) -> String {
    format!("\"#{:02x}{:02x}{:02x}\"", c[0], c[1], c[2])
}

pub fn python(curve: &GrowthCurve, lab: &Lab) -> String {
    let style = &curve.style;
    let data: String = rows(curve, lab)
        .iter()
        .map(|(s, t, v)| format!("    ({}, {t}, {v}),\n", quoted(s)))
        .collect();
    let colours: String = curve
        .series
        .iter()
        .map(|s| format!("    {}: {},\n", quoted(s.display_name()), colour(s.colour)))
        .collect();
    let spread = match style.error {
        ErrorKind::None => "None",
        ErrorKind::Sd => "\"sd\"",
        ErrorKind::Sem => "\"sem\"",
    };
    let scale = match style.y_scale {
        Scale::Linear => "",
        Scale::Log10 => "ax.set_yscale(\"log\")\n",
        Scale::Log2 => "ax.set_yscale(\"log\", base=2)\n",
    };
    format!(
        r#"#!/usr/bin/env python3
"""Growth curve exported by Severo. Needs matplotlib."""

from math import sqrt
from statistics import mean, stdev

import matplotlib.pyplot as plt

# (series, time, value); equal times are replicates.
DATA = [
{data}]
COLOURS = {{
{colours}}}
ERROR = {spread}

fig, ax = plt.subplots(figsize=({width:.3}, {height:.3}))
for name, colour in COLOURS.items():
    times = sorted({{t for s, t, _ in DATA if s == name}})
    groups = [[v for s, t, v in DATA if s == name and t == time] for time in times]
    means = [mean(g) for g in groups]
    errors = None
    if ERROR:
        errors = [
            stdev(g) / (sqrt(len(g)) if ERROR == "sem" else 1) if len(g) > 1 else 0
            for g in groups
        ]
    ax.errorbar(times, means, yerr=errors, label=name, color=colour,
                marker="o", capsize=3, linewidth={line})
{scale}ax.set_title({title})
ax.set_xlabel({x})
ax.set_ylabel({y})
ax.spines[["top", "right"]].set_visible(False)
ax.grid(axis="y", alpha=0.3)
ax.legend(frameon=False)
fig.tight_layout()
fig.savefig("growth.png", dpi=300)
plt.show()
"#,
        width = f64::from(style.width_pt) / 72.0,
        height = f64::from(style.height_pt) / 72.0,
        line = style.line_width,
        title = quoted(&style.title),
        x = quoted(&figure::x_label(curve)),
        y = quoted(&figure::y_label(curve)),
    )
}

pub fn r(curve: &GrowthCurve, lab: &Lab) -> String {
    let style = &curve.style;
    let rows = rows(curve, lab);
    let column = |f: fn(&(String, f64, f64)) -> String| {
        rows.iter().map(f).collect::<Vec<_>>().join(",\n    ")
    };
    let colours: Vec<String> = curve
        .series
        .iter()
        .map(|s| format!("{} = {}", quoted(s.display_name()), colour(s.colour)))
        .collect();
    let spread = match style.error {
        ErrorKind::None => "function(v) 0",
        ErrorKind::Sd => "function(v) if (length(v) > 1) sd(v) else 0",
        ErrorKind::Sem => "function(v) if (length(v) > 1) sd(v) / sqrt(length(v)) else 0",
    };
    let scale = match style.y_scale {
        Scale::Linear => "",
        Scale::Log10 => " +\n  scale_y_log10()",
        Scale::Log2 => " +\n  scale_y_continuous(trans = \"log2\")",
    };
    format!(
        r#"# Growth curve exported by Severo. Needs ggplot2.
library(ggplot2)

# Equal times are replicates.
data <- data.frame(
  series = c(
    {series}),
  time = c(
    {time}),
  value = c(
    {value}))

spread <- {spread}
sums <- aggregate(value ~ series + time, data, mean)
sums$error <- aggregate(value ~ series + time, data, spread)$value

plot <- ggplot(sums, aes(time, value, colour = series)) +
  geom_errorbar(aes(ymin = value - error, ymax = value + error), width = 0) +
  geom_line(linewidth = {line}) +
  geom_point(size = 2) +
  scale_colour_manual(values = c({colours})){scale} +
  labs(title = {title}, x = {x}, y = {y}, colour = NULL) +
  theme_classic(base_size = {font})

ggsave("growth.png", plot, width = {width}, height = {height}, units = "pt", dpi = 300)
"#,
        series = column(|r| quoted(&r.0)),
        time = column(|r| r.1.to_string()),
        value = column(|r| r.2.to_string()),
        line = style.line_width / 2.0,
        colours = colours.join(", "),
        title = quoted(&style.title),
        x = quoted(&figure::x_label(curve)),
        y = quoted(&figure::y_label(curve)),
        font = style.font_size,
        width = style.width_pt,
        height = style.height_pt,
    )
}
