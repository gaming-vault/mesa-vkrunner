// Copyright (C) 2018 Intel Corporation
// Copyright 2023 Neil Roberts
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the "Software"),
// to deal in the Software without restriction, including without limitation
// the rights to use, copy, modify, merge, publish, distribute, sublicense,
// and/or sell copies of the Software, and to permit persons to whom the
// Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice (including the next
// paragraph) shall be included in all copies or substantial portions of the
// Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL
// THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
// FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

// This script is used to generate format_table.rs from vulkan.h. It
// is run automatically as part of the build process.

use regex::Regex;
use tera::Tera;
use std::collections::HashMap;
use std::path::PathBuf;
use std::fs::File;
use std::env;
use lazy_static::lazy_static;
use serde::Serialize;

lazy_static! {
    static ref SKIP_RE: Regex = Regex::new(
        r"(?:_BLOCK(?:_IMG)?|_KHR|^UNDEFINED|^RANGE_SIZE|^MAX_ENUM|_RANGE)$"
    ).unwrap();
}

lazy_static! {
    static ref COMPONENT_RE: Regex = Regex::new(r"([A-Z]+)([0-9]+)").unwrap();
}

lazy_static! {
    static ref COMPONENTS_RE: Regex = Regex::new(
        r"^(?:[A-Z][0-9]+)+$"
    ).unwrap();
}

lazy_static! {
    static ref STUB_RE: Regex = Regex::new(r"^X([0-9]+)$").unwrap();
}

lazy_static! {
    static ref PACK_RE: Regex = Regex::new(r"^PACK([0-9]+)$").unwrap();
}

lazy_static! {
    static ref MODE_RE: Regex = Regex::new(
        r"^(?:[US](?:NORM|SCALED|INT|FLOAT)|SRGB)$"
    ).unwrap();
}

static TEMPLATE: &'static str = include_str!("make_formats.template");

#[derive(Serialize)]
struct Format {
    name: String,
    packed_size: Option<u16>,
    components: Vec<Component>,
}

#[derive(Serialize)]
struct Component {
    letter: char,
    size: u16,
    mode: String,
}

fn get_formats<'a, I: IntoIterator<Item = &'a String>>(
    enum_values: I
) -> Vec<Format> {
    enum_values.into_iter()
        // Strip the VK_FORMAT prefix and skip any that don’t have it
        .filter_map(|value| value.strip_prefix("VK_FORMAT_"))
        // Skip any formats that match SKIP_RE
        .filter(|value| !SKIP_RE.is_match(value))
        // Convert to Format
        .filter_map(|value| {
            get_components(value).map(|(components, packed_size)| {
                Format {
                    name: value.to_string(),
                    packed_size,
                    components,
                }
            })
        })
        .collect()
}

fn get_components(name: &str) -> Option<(Vec<Component>, Option<u16>)> {
    let mut parts = name.split('_');
    let mut components = Vec::new();
    let mut packed_size = None;

    while let Some(part) = parts.next() {
        if let Some(captures) = STUB_RE.captures(part) {
            components.push(Component {
                letter: 'X',
                size: captures[1].parse().unwrap(),
                mode: "UNORM".to_string(),
            });
            continue;
        }

        if COMPONENTS_RE.is_match(part) {
            let Some(mode) = parts.next()
            else {
                return None;
            };

            if !MODE_RE.is_match(mode) {
                return None;
            }

            for captures in COMPONENT_RE.captures_iter(part) {
                let letter = captures[1].chars().next().unwrap();

                if !"RGBADSX".contains(letter) {
                    return None;
                }

                components.push(Component {
                    letter,
                    size: captures[2].parse().unwrap(),
                    mode: mode.to_string(),
                });
            }

            continue;
        }

        if let Some(captures) = PACK_RE.captures(part) {
            packed_size = Some(captures[1].parse().unwrap());
            continue;
        }

        return None;
    }

    Some((components, packed_size))
}

pub fn make_formats(enums: &HashMap<String, Vec<String>>) {
    let mut format_names = enums["VkFormat"].to_owned();
    format_names.sort();

    let formats = get_formats(format_names.iter());

    let mut context = tera::Context::new();
    context.insert("formats", &formats);

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap())
        .join("format_table.rs");
    let out_file = File::create(out_path).unwrap();

    let mut tera = Tera::default();
    tera.add_raw_template("format_table", TEMPLATE).unwrap();
    tera.render_to("format_table", &context, out_file).unwrap();
}
