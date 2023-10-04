// Copyright (C) 2019 Intel Corporation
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

// This script is used to generate features.rs from vulkan.h. It is
// run automatically as part of the build process.

use tera::Tera;
use std::collections::{HashSet, HashMap};
use std::path::PathBuf;
use std::fs::File;
use std::env;
use serde::Serialize;
use std::fmt::Write;

struct ExtensionData {
    // This will be prepended to the extension name and appended to the
    // struct name and type
    vendor: &'static str,
    name: &'static str,
    // If None these two will be generated from the extension name
    struct_name: Option<&'static str>,
    struct_type: Option<&'static str>,
}

static EXTENSIONS: [ExtensionData; 27] = [
    ExtensionData {
        vendor: "KHR",
        name: "16BIT_STORAGE",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "8BIT_STORAGE",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "ASTC_DECODE_MODE",
        struct_name: Some("VkPhysicalDeviceASTCDecodeFeatures"),
        struct_type: Some("ASTC_DECODE_FEATURES")
    },
    ExtensionData {
        vendor: "EXT",
        name: "BLEND_OPERATION_ADVANCED",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "BUFFER_DEVICE_ADDRESS",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "COMPUTE_SHADER_DERIVATIVES",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "CONDITIONAL_RENDERING",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "CORNER_SAMPLED_IMAGE",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "DESCRIPTOR_INDEXING",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "SCISSOR_EXCLUSIVE",
        struct_name: None,
        struct_type: Some("EXCLUSIVE_SCISSOR_FEATURES"),
    },
    ExtensionData {
        vendor: "KHR",
        name: "SHADER_FLOAT16_INT8",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "FRAGMENT_DENSITY_MAP",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "FRAGMENT_SHADER_BARYCENTRIC",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "INLINE_UNIFORM_BLOCK",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "MEMORY_PRIORITY",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "MESH_SHADER",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "MULTIVIEW",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "REPRESENTATIVE_FRAGMENT_TEST",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "SAMPLER_YCBCR_CONVERSION",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "SCALAR_BLOCK_LAYOUT",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "SHADER_ATOMIC_INT64",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "SHADER_IMAGE_FOOTPRINT",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "NV",
        name: "SHADING_RATE_IMAGE",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "TRANSFORM_FEEDBACK",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "VARIABLE_POINTERS",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "EXT",
        name: "VERTEX_ATTRIBUTE_DIVISOR",
        struct_name: None,
        struct_type: None,
    },
    ExtensionData {
        vendor: "KHR",
        name: "VULKAN_MEMORY_MODEL",
        struct_name: None,
        struct_type: None,
    },
];

impl ExtensionData {
    fn struct_name(&self) -> String {
        self.struct_name
            .map(str::to_string)
            .unwrap_or_else(|| {
                let mut result = "VkPhysicalDevice".to_string();

                let mut struct_type = String::new();
                self.base_struct_type(&mut struct_type);

                for part in struct_type.split('_') {
                    capitalize_part(&mut result, part);
                }

                result
            })
    }

    fn base_struct_type(&self, result: &mut String) {
        match self.struct_type {
            Some(struct_type) => result.push_str(struct_type),
            None => {
                write!(result, "{}_FEATURES", self.name).unwrap();
            },
        }
    }

    fn struct_type(&self) -> String {
        let mut result = "VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_".to_string();
        self.base_struct_type(&mut result);

        result
    }
}

#[derive(Serialize)]
struct Extension {
    vendor: &'static str,
    name: &'static str,
    struct_name: String,
    struct_type: String,
    features: Vec<String>,
}

static TEMPLATE: &'static str = include_str!("make_features.template");

fn capitalize_part(result: &mut String, mut part: &str) {
    let mut chars = part.chars();

    // Copy any leading digits directly
    while let Some(ch) = chars.next() {
        if ch.is_digit(10) {
            result.push(ch);
            part = chars.as_str();
        } else {
            break;
        }
    }

    let mut chars = part.chars();

    // Capitalise the first character
    if let Some(ch) = chars.next() {
        result.extend(ch.to_uppercase());
        part = chars.as_str();
    }

    // Append any remaining characters as lowercase
    result.extend(part.chars().map(char::to_lowercase).flatten());
}

fn get_struct_features(
    structs: &HashMap<String, Vec<String>>,
    struct_name: &str,
    vendor: Option<&str>,
) -> Vec<String> {
    structs.get(struct_name)
        .unwrap_or_else(|| {
            // Try with the vendor name
            vendor.and_then(|vendor| {
                structs.get(&format!("{}{}", struct_name, vendor))
            }).unwrap_or_else(|| {
                panic!(
                    "Missing definition for struct {} in Vulkan headers",
                    struct_name,
                );
            })
        })
        .iter()
        .filter(|feature| {
            feature.as_str() != "sType" && feature.as_str() != "pNext"
        })
        .map(String::to_owned)
        .collect()
}

fn validate_features_are_unique(
    extensions: &[Extension],
    base_features: &[String],
) {
    let mut all_features = HashSet::new();

    for feature in extensions
        .iter()
        .map(|e| e.features.iter())
        .flatten()
        .chain(base_features.iter())
    {
        if !all_features.insert(feature.to_string()) {
            panic!("Feature {} is not unique", feature);
        }
    }
}

pub fn make_features(structs: &HashMap<String, Vec<String>>) {
    let extensions = EXTENSIONS
        .iter()
        .map(|e| {
            let struct_name = e.struct_name();
            let features = get_struct_features(
                structs,
                &struct_name,
                Some(e.vendor)
            );

            Extension {
                vendor: e.vendor,
                name: e.name,
                struct_name,
                struct_type: e.struct_type(),
                features,
            }
        })
        .collect::<Vec<_>>();

    let base_features = get_struct_features(
        structs,
        "VkPhysicalDeviceFeatures",
        None, // vendor
    );

    validate_features_are_unique(&extensions, &base_features);

    let mut context = tera::Context::new();
    context.insert("extensions", &extensions);
    context.insert("base_features", &base_features);

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap())
        .join("features.rs");
    let out_file = File::create(out_path).unwrap();

    let mut tera = Tera::default();
    tera.add_raw_template("features", TEMPLATE).unwrap();
    tera.render_to("features", &context, out_file).unwrap();
}
