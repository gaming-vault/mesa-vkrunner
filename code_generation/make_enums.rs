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

// This script is used to generate enum_table.rs from vulkan.h. It is
// run as part of the build process.

use tera::Tera;
use std::collections::HashMap;
use std::path::PathBuf;
use std::fs::File;
use std::env;

static ENUMS: [&'static str; 10] = [
    "VkPolygonMode",
    "VkCullModeFlagBits",
    "VkFrontFace",
    "VkPrimitiveTopology",
    "VkLogicOp",
    "VkBlendFactor",
    "VkBlendOp",
    "VkColorComponentFlagBits",
    "VkCompareOp",
    "VkStencilOp"
];

static TEMPLATE: &'static str = include_str!("make_enums.template");

pub fn make_enums(enums: &HashMap<String, Vec<String>>) {
    let mut enums: Vec<String> = ENUMS
        .iter()
        .map(|enum_name| enums[*enum_name].iter())
        .flatten()
        .map(|value_name| value_name.clone())
        .collect();

    enums.sort();

    let mut context = tera::Context::new();
    context.insert("enums", &enums);

    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap())
        .join("enum_table.rs");
    let out_file = File::create(out_path).unwrap();

    let mut tera = Tera::default();
    tera.add_raw_template("enum_table", TEMPLATE).unwrap();
    tera.render_to("enum_table", &context, out_file).unwrap();
}
