// vkrunner
//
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

mod code_generation;

use std::env;
use std::path::PathBuf;
use std::rc::Rc;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug)]
struct DataSet {
    enums: HashMap<String, Vec<String>>,
    structs: HashMap<String, Vec<String>>,
}

#[derive(Debug)]
struct DataCollector {
    data_set: Rc<RefCell<DataSet>>,
}

impl DataCollector {
    fn new(data_set: Rc<RefCell<DataSet>>) -> DataCollector {
        DataCollector {
            data_set,
        }
    }
}

impl DataSet {
    fn new() -> DataSet {
        DataSet {
            enums: HashMap::new(),
            structs: HashMap::new(),
        }
    }

    fn add_enum_value(&mut self, enum_name: String, value_name: String) {
        self.enums
            .entry(enum_name)
            .or_insert_with(|| Vec::new())
            .push(value_name);
    }

    fn add_field(&mut self, type_name: String, field_name: String) {
        self.structs
            .entry(type_name)
            .or_insert_with(|| Vec::new())
            .push(field_name);
    }
}

impl bindgen::callbacks::ParseCallbacks for DataCollector {
    fn enum_variant_name(
        &self,
        enum_name: Option<&str>,
        value_name: &str,
        _variant_value: bindgen::callbacks::EnumVariantValue
    ) -> Option<String> {
        if let Some(enum_name) = enum_name
            .and_then(|e| e.strip_prefix("enum "))
        {
            self.data_set.borrow_mut().add_enum_value(
                enum_name.to_string(),
                value_name.to_string()
            );
        }

        None
    }

    fn field_visibility(
        &self,
        info: bindgen::callbacks::FieldInfo,
    ) -> Option<bindgen::FieldVisibilityKind> {
        self.data_set.borrow_mut().add_field(
            info.type_name.to_string(),
            info.field_name.to_string(),
        );

        None
    }
}

fn main() {
    let header = ["include", "vulkan", "vulkan.h"].iter().collect::<PathBuf>();

    let data_set = Rc::new(RefCell::new(DataSet::new()));

    let bindings = bindgen::Builder::default()
        // The input header we would like to generate
        // bindings for.
        .header(header.to_str().unwrap())
        // Only generate types and variables
        .with_codegen_config(
            bindgen::CodegenConfig::TYPES
                | bindgen::CodegenConfig::VARS
        )
        // Don’t prepend the enum name
        .prepend_enum_name(false)
        // Limit the types that we generate bindings for
        .allowlist_type(r"^(PFN|Vk).*")
        .allowlist_var(r"^VK_.*")
        // Derive the default trait
        .derive_default(true)
        // Specifiy the include path so that it can find the other headers
        .clang_arg("-Iinclude")
        // Tell cargo to invalidate the built crate whenever any of the
        // included header files changed.
        .parse_callbacks(Box::new(bindgen::CargoCallbacks))
        // Collect the enums that bindgen sees
        .parse_callbacks(Box::new(DataCollector::new(Rc::clone(&data_set))))
        // Finish the builder and generate the bindings
        .generate()
        // Unwrap the Result and panic on failure
        .expect("Unable to generate bindings");

    // Write the bindings to the $OUT_DIR/vulkan_bindings.rs file.
    let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());
    bindings
        .write_to_file(out_path.join("vulkan_bindings.rs"))
        .expect("Couldn't write bindings!");

    code_generation::make_enums::make_enums(&data_set.borrow().enums);
    code_generation::make_formats::make_formats(&data_set.borrow().enums);
    code_generation::make_features::make_features(&data_set.borrow().structs);
    code_generation::make_vulkan_funcs_data::make_vulkan_funcs_data();
    code_generation::make_pipeline_key_data::make_pipeline_key_data();
}
