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

// This script is used to generate pipeline_key_data.rs. It is run
// automatically as part of the build process.

use tera::Tera;
use std::path::PathBuf;
use std::fs::File;
use std::env;
use serde::Serialize;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Serialize)]
struct Structure {
    name: &'static str,
    variable: &'static str,
    children: Vec<StructureChild>,
}

#[derive(Serialize)]
enum StructureChild {
    Structure(Structure),
    Property(Property),
}

#[derive(Serialize, Clone)]
struct Property {
    vk_type: &'static str,
    base_type: &'static str,
    name: &'static str,
    default: &'static str,
    num: usize,
}

struct StructureData {
    structures: Vec<Structure>,
    properties: Vec<Property>,
    counts: HashMap<&'static str, usize>,
}

static STRUCTURE_DATA: &'static str = include_str!("pipeline_key_data.txt");
static TEMPLATE: &'static str = include_str!("make_pipeline_key_data.template");

impl StructureData {
    fn new(text: &'static str) -> StructureData {
        let mut stack = vec![Structure {
            name: "root",
            variable: "root",
            children: Vec::new(),
        }];

        let mut data = StructureData {
            structures: Vec::new(),
            properties: Vec::new(),
            counts: HashMap::new(),
        };

        for (line_num, line) in text.lines().enumerate() {
            let line = line.trim();

            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if line == "}" {
                if stack.len() < 2 {
                    eprintln!("line {}: unbalanced bracket", line_num + 1);
                    panic!();
                }

                let child = StructureChild::Structure(stack.pop().unwrap());

                stack.last_mut().unwrap().children.push(child);

                continue;
            }

            if let Some(line) = line.strip_suffix('{') {
                let mut parts = line.trim_end().split_whitespace();

                let Some(name) = parts.next()
                else {
                    eprintln!("line {}: missing structure name", line_num + 1);
                    panic!();
                };

                let Some(variable) = parts.next()
                else {
                    eprintln!("line {}: missing variable name", line_num + 1);
                    panic!();
                };

                if parts.next().is_some() {
                    eprintln!("line {}: extra data after struct", line_num + 1);
                    panic!();
                }

                stack.push(Structure {
                    name,
                    variable,
                    children: Vec::new(),
                });

                continue;
            }

            if stack.len() <= 1 {
                eprintln!("line {}: property at root level", line_num + 1);
                panic!();
            }

            let Some((vk_type, rest)) = line.split_once(char::is_whitespace)
            else {
                eprintln!("line {}: missing vk_type", line_num + 1);
                panic!();
            };

            let base_type = vk_type_as_base_type(vk_type)
                .unwrap_or_else(|| {
                    eprintln!(
                        "line {}: unsupported Vulkan type: {}",
                        line_num + 1,
                        vk_type,
                    );
                    panic!();
                });

            let Some((name, rest)) =
                rest.trim_start().split_once(char::is_whitespace)
            else {
                eprintln!("line {}: missing name", line_num + 1);
                panic!();
            };

            let default = rest.trim_start();

            let property = Property {
                vk_type,
                base_type,
                name,
                default,
                num: *data.counts.get(base_type).unwrap_or(&0),
            };

            data.add_property(&property);

            let child = StructureChild::Property(property);

            stack.last_mut().unwrap().children.push(child);
        }

        if stack.len() != 1 {
            eprintln!("missing }} at end of structure data");
            panic!();
        }

        data.structures.extend(
            stack
                .pop()
                .unwrap()
                .children
                .into_iter()
                .map(|child| {
                    let StructureChild::Structure(structure) = child
                    else {
                        panic!();
                    };
                    structure
                })
        );

        data.properties.sort_by(|a, b| a.name.cmp(b.name));

        data
    }

    fn add_property(&mut self, property: &Property) {
        self.properties.push(property.clone());
        self.counts.entry(property.base_type)
            .and_modify(|count| *count += 1)
            .or_insert(1);
    }

    fn property_num(&self, name: &str) -> usize {
        self.properties.iter().find(|prop| prop.name == name).unwrap().num
    }
}

fn vk_type_as_base_type(vk_type: &str) -> Option<&'static str> {
    match vk_type {
        "vk::VkBool32" => Some("bool"),
        "f32" => Some("float"),
        "u32" => Some("int"),
        other if other.starts_with("vk::Vk") => Some("int"),
        _ => None,
    }
}

fn add_indent(indent: u32, result: &mut String) {
    for _ in 0..indent {
        result.push(' ');
    }
}

fn make_setters(structure: &Structure, indent: u32, result: &mut String) {
    add_indent(indent, result);
    result.push_str("{\n");
    add_indent(indent + 4, result);

    writeln!(
        result,
        "let s = unsafe {{ std::mem::transmute::<_, &mut vk::{}>(s.{}) }};",
        structure.name,
        structure.variable,
    ).unwrap();

    for child in structure.children.iter() {
        match child {
            StructureChild::Structure(structure) => {
                make_setters(structure, indent + 4, result);
            },
            StructureChild::Property(property) => {
                add_indent(indent + 4, result);
                writeln!(
                    result,
                    "s.{} = key.{}_properties[{}] as {};",
                    property.name,
                    property.base_type,
                    property.num,
                    property.vk_type,
                ).unwrap();
            },
        }
    }

    add_indent(indent, result);
    result.push_str("}\n");
}

pub fn make_pipeline_key_data() {
    let data = StructureData::new(STRUCTURE_DATA);

    let mut setters = String::new();

    for structure in data.structures.iter() {
        make_setters(structure, 4, &mut setters);
    }

    let mut context = tera::Context::new();
    context.insert("properties", &data.properties);
    context.insert("counts", &data.counts);
    context.insert("topology_prop_num", &data.property_num("topology"));
    context.insert(
        "patch_control_points_prop_num",
        &data.property_num("patchControlPoints")
    );
    context.insert("setters", &setters);

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap())
        .join("pipeline_key_data.rs");
    let out_file = File::create(out_path).unwrap();

    let mut tera = Tera::default();
    tera.add_raw_template("pipeline_key_data", TEMPLATE).unwrap();
    tera.render_to("pipeline_key_data", &context, out_file).unwrap();
}
