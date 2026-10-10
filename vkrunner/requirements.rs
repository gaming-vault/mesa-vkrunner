// vkrunner
//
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

use crate::vk;
use crate::vulkan_funcs;
use crate::vulkan_funcs::{NEXT_PTR_OFFSET, FIRST_FEATURE_OFFSET};
use crate::result;
use std::mem;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::convert::TryInto;
use std::fmt;
use std::cell::UnsafeCell;
use std::ptr;


#[derive(Debug)]
struct Extension {
    // The name of the extension that provides this set of features
    // stored as a null-terminated byte sequence. It is stored this
    // way because that is how bindgen generates string literals from
    // headers.
    name_bytes: &'static [u8],
    // The size of the corresponding features struct
    struct_size: usize,
    // The enum for this struct
    struct_type: vk::VkStructureType,
    // List of feature names in this extension in the order they
    // appear in the features struct. The names are as written in the
    // struct definition.
    features: &'static [&'static str],
}

impl Extension {
    fn name(&self) -> &'static str {
        // The name comes from static data so it should always be
        // valid
        CStr::from_bytes_with_nul(self.name_bytes)
            .unwrap()
            .to_str()
            .unwrap()
    }
}

include!("features.rs");

// Lazily generated extensions data used for passing to Vulkan
struct LazyExtensions {
    // All of the null-terminated strings concatenated into a buffer
    strings: Vec<u8>,
    // Pointers to the start of each string
    pointers: Vec<* const u8>,
}

// Lazily generated structures data used for passing to Vulkan
struct LazyStructures {
    // A buffer used to return a linked chain of structs that can be
    // accessed from C.
    list: Vec<u8>,
}

// Number of features in VkPhysicalDeviceFeatures. The struct is just
// a series of VkBool32 so we should be able to safely calculate the
// number based on the struct size.
const N_PHYSICAL_DEVICE_FEATURES: usize =
    mem::size_of::<vk::VkPhysicalDeviceFeatures>()
    / mem::size_of::<vk::VkBool32>();

// Lazily generated VkPhysicalDeviceFeatures struct to pass to Vulkan
struct LazyBaseFeatures {
    // Array big enough to store a VkPhysicalDeciveFeatures struct.
    // It’s easier to manipulate as an array instead of the actual
    // struct because we want to update the bools by index.
    bools: [vk::VkBool32; N_PHYSICAL_DEVICE_FEATURES],
}

#[derive(Debug, Default, Clone)]
pub struct CooperativeMatrix {
    pub m_size: Option<u32>,
    pub n_size: Option<u32>,
    pub k_size: Option<u32>,
    pub a_type: Option<vk::VkComponentTypeKHR>,
    pub b_type: Option<vk::VkComponentTypeKHR>,
    pub c_type: Option<vk::VkComponentTypeKHR>,
    pub result_type: Option<vk::VkComponentTypeKHR>,
    pub saturating_accumulation: Option<vk::VkBool32>,
    pub scope: Option<vk::VkScopeKHR>,

    pub line: String,
}

#[derive(Debug)]
pub struct Requirements {
    // Minimum vulkan version
    version: u32,
    // Extension names explicitly requested by the script. Keep these separate
    // so a later legacy requirement can replace an implicitly added extension.
    explicit_extensions: HashSet<String>,
    // Set of extension names required, including those implied by features
    extensions: HashSet<String>,
    // A map indexed by extension number. The value is an array of
    // bools representing whether we need each feature in the
    // extension’s feature struct.
    features: HashMap<usize, Box<[bool]>>,
    // An array of bools corresponding to each feature in the base
    // VkPhysicalDeviceFeatures struct
    base_features: [bool; N_BASE_FEATURES],
    // Required subgroup size to be used with
    // VkPipelineShaderStageRequiredSubgroupSizeCreateInfo.
    pub required_subgroup_size: Option<u32>,

    cooperative_matrix_reqs: Vec<CooperativeMatrix>,

    // The rest of the struct is lazily created from the above data
    // and shouldn’t be part of the PartialEq implementation.

    lazy_extensions: UnsafeCell<Option<LazyExtensions>>,
    lazy_structures: UnsafeCell<Option<LazyStructures>>,
    lazy_base_features: UnsafeCell<Option<LazyBaseFeatures>>,
}

/// Error returned by [Requirements::check]
#[derive(Debug)]
pub enum Error {
    EnumerateDeviceExtensionPropertiesFailed,
    ExtensionMissingNullTerminator,
    ExtensionInvalidUtf8,
    /// A required base feature from VkPhysicalDeviceFeatures is missing.
    MissingBaseFeature(usize),
    /// A required extension is missing. The string is the name of the
    /// extension.
    MissingExtension(String),
    /// A required feature is missing.
    MissingFeature { extension: &'static str, feature: &'static str },
    /// The API version reported by the driver is too low
    VersionTooLow { required_version: u32, actual_version: u32 },
    /// Required subgroup size out of supported range.
    RequiredSubgroupSizeInvalid { size: u32, min: u32, max: u32 },
    MissingCooperativeMatrixProperties(String),
}

impl Error {
    pub fn result(&self) -> result::Result {
        match self {
            Error::EnumerateDeviceExtensionPropertiesFailed => {
                result::Result::Fail
            },
            Error::ExtensionMissingNullTerminator => result::Result::Fail,
            Error::ExtensionInvalidUtf8 => result::Result::Fail,
            Error::MissingBaseFeature(_) => result::Result::Skip,
            Error::MissingExtension(_) => result::Result::Skip,
            Error::MissingFeature { .. } => result::Result::Skip,
            Error::VersionTooLow { .. } => result::Result::Skip,
            Error::RequiredSubgroupSizeInvalid { .. } => result::Result::Skip,
            Error::MissingCooperativeMatrixProperties(_) => result::Result::Skip,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::EnumerateDeviceExtensionPropertiesFailed => {
                write!(f, "vkEnumerateDeviceExtensionProperties failed")
            },
            Error::ExtensionMissingNullTerminator => {
                write!(
                    f,
                    "NULL terminator missing in string returned from \
                     vkEnumerateDeviceExtensionProperties"
                )
            },
            Error::ExtensionInvalidUtf8 => {
                write!(
                    f,
                    "Invalid UTF-8 in string returned from \
                     vkEnumerateDeviceExtensionProperties"
                )
            },
            &Error::MissingBaseFeature(feature_num) => {
                write!(
                    f,
                    "Missing required feature: {}",
                    BASE_FEATURES[feature_num],
                )
            },
            Error::MissingExtension(s) => {
                write!(f, "Missing required extension: {}", s)
            },
            &Error::MissingFeature { extension, feature } => {
                write!(
                    f,
                    "Missing required feature “{}” from extension “{}”",
                    feature,
                    extension,
                )
            },
            &Error::VersionTooLow { required_version, actual_version } => {
                let (req_major, req_minor, req_patch) =
                    extract_version(required_version);
                let (actual_major, actual_minor, actual_patch) =
                    extract_version(actual_version);
                write!(
                    f,
                    "Vulkan API version {}.{}.{} required but the driver \
                     reported {}.{}.{}",
                    req_major, req_minor, req_patch,
                    actual_major, actual_minor, actual_patch,
                )
            },
            &Error::RequiredSubgroupSizeInvalid { size, min, max } => {
                write!(
                    f,
                    "Required subgroup size {} is not in the supported range {}-{}",
                    size, min, max
                )
            },
            Error::MissingCooperativeMatrixProperties(s) => {
                write!(f, "Physical device can't fulfill cooperative matrix requirements: {}", s.trim())
            },
        }
    }
}

/// Convert a decomposed Vulkan version into an integer. This is the
/// same as the `VK_MAKE_VERSION` macro in the Vulkan headers.
pub const fn make_version(major: u32, minor: u32, patch: u32) -> u32 {
    (major << 22) | (minor << 12) | patch
}

/// Decompose a Vulkan version into its component major, minor and
/// patch parts. This is the equivalent of the `VK_VERSION_MAJOR`,
/// `VK_VERSION_MINOR` and `VK_VERSION_PATCH` macros in the Vulkan
/// header.
pub const fn extract_version(version: u32) -> (u32, u32, u32) {
    (version >> 22, (version >> 12) & 0x3ff, version & 0xfff)
}

impl Requirements {
    pub fn new() -> Requirements {
        Requirements {
            version: make_version(1, 0, 0),
            explicit_extensions: HashSet::new(),
            extensions: HashSet::new(),
            features: HashMap::new(),
            base_features: [false; N_BASE_FEATURES],
            required_subgroup_size: None,
            lazy_extensions: UnsafeCell::new(None),
            lazy_structures: UnsafeCell::new(None),
            lazy_base_features: UnsafeCell::new(None),
            cooperative_matrix_reqs: Vec::new(),
        }
    }

    /// Get the required Vulkan version that was previously set with
    /// [add_version](Requirements::add_version).
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Set the minimum required Vulkan version.
    pub fn add_version(&mut self, major: u32, minor: u32, patch: u32) {
        self.version = std::cmp::max(self.version, make_version(major, minor, patch));
    }

    pub fn add_cooperative_matrix_req(&mut self, req: CooperativeMatrix) {
        self.cooperative_matrix_reqs.push(req);
    }

    fn update_lazy_extensions(&self) -> &[* const u8] {
        // SAFETY: The only case where lazy_extensions will be
        // modified is if it is None and the only way for that to
        // happen is if something modifies the requirements through a
        // mutable reference. If that is the case then at that point
        // there were no other references to the requirements so
        // nothing can be holding a reference to the lazy data.
        let extensions = unsafe {
            match &mut *self.lazy_extensions.get() {
                Some(data) => return data.pointers.as_ref(),
                option @ None => {
                    option.insert(LazyExtensions {
                        strings: Vec::new(),
                        pointers: Vec::new(),
                    })
                },
            }
        };

        // Store a list of offsets into the c_extensions array for
        // each extension. We can’t directly store the pointers yet
        // because the Vec will probably be reallocated while we are
        // adding to it.
        let mut offsets = Vec::<usize>::new();

        for extension in self.extensions.iter() {
            offsets.push(extensions.strings.len());

            extensions.strings.extend_from_slice(extension.as_bytes());
            // Add the null terminator
            extensions.strings.push(0);
        }

        let base_ptr = extensions.strings.as_ptr();

        extensions.pointers.reserve(offsets.len());

        for offset in offsets {
            // SAFETY: These are all valid offsets into the
            // c_extensions Vec so they should all be in the same
            // allocation and no overflow is possible.
            extensions.pointers.push(unsafe { base_ptr.add(offset) });
        }

        extensions.pointers.as_ref()
    }

    /// Return a reference to an array of pointers to C-style strings
    /// that can be passed to `vkCreateDevice`.
    pub fn c_extensions(&self) -> &[* const u8] {
        self.update_lazy_extensions()
    }

    // Make a linked list of features structures that is suitable for
    // passing to VkPhysicalDeviceFeatures2 or vkCreateDevice. All of
    // the bools are set to 0. The vec with the structs is returned as
    // well as a list of offsets to the bools along with the extension
    // number.
    fn make_empty_structures(
        &self
    ) -> (Vec<u8>, Vec<(usize, usize)>)
    {
        let mut structures = Vec::new();

        // Keep an array of offsets and corresponding extension num in a
        // vec for each structure that will be returned. The offset is
        // also used to update the pNext pointers. We have to do this
        // after filling the vec because the vec will probably
        // reallocate while we are adding to it which would invalidate
        // the pointers.
        let mut offsets = Vec::<(usize, usize)>::new();

        for (&extension_num, features) in self.features.iter() {
            let extension = self.feature_extension(extension_num);

            // Make sure the struct size is big enough to hold all of
            // the bools
            assert!(
                extension.struct_size
                    >= (FIRST_FEATURE_OFFSET
                        + features.len() * mem::size_of::<vk::VkBool32>())
            );

            let offset = structures.len();
            structures.resize(offset + extension.struct_size, 0);

            // The structure type is the first field in the structure
            let type_end = offset + mem::size_of::<vk::VkStructureType>();
            structures[offset..type_end]
                .copy_from_slice(&extension.struct_type.to_ne_bytes());

            offsets.push((offset + FIRST_FEATURE_OFFSET, extension_num));
        }

        let mut last_offset = 0;

        for &(offset, _) in &offsets[1..] {
            let offset = offset - FIRST_FEATURE_OFFSET;

            // SAFETY: The offsets are all valid offsets into the
            // structures vec so they should all be in the same
            // allocation and no overflow should occur.
            let ptr = unsafe { structures.as_ptr().add(offset) };

            let ptr_start = last_offset + NEXT_PTR_OFFSET;
            let ptr_end = ptr_start + mem::size_of::<*const u8>();
            structures[ptr_start..ptr_end]
                .copy_from_slice(&(ptr as usize).to_ne_bytes());

            last_offset = offset;
        }

        (structures, offsets)
    }

    fn update_lazy_structures(&self) -> &[u8] {
        // SAFETY: The only case where lazy_structures will be
        // modified is if it is None and the only way for that to
        // happen is if something modifies the requirements through a
        // mutable reference. If that is the case then at that point
        // there were no other references to the requirements so
        // nothing can be holding a reference to the lazy data.
        let (structures, offsets) = unsafe {
            match &mut *self.lazy_structures.get() {
                Some(data) => return data.list.as_slice(),
                option @ None => {
                    let (list, offsets) = self.make_empty_structures();

                    (option.insert(LazyStructures { list }), offsets)
                },
            }
        };

        for (offset, extension_num) in offsets {
            let features = &self.features[&extension_num];

            for (feature_num, &feature) in features.iter().enumerate() {
                let feature_start =
                    offset
                    + mem::size_of::<vk::VkBool32>()
                    * feature_num;
                let feature_end =
                    feature_start + mem::size_of::<vk::VkBool32>();

                structures.list[feature_start..feature_end]
                    .copy_from_slice(&(feature as vk::VkBool32).to_ne_bytes());
            }
        }

        structures.list.as_slice()
    }

    /// Return a pointer to a linked list of feature structures that
    /// can be passed to `vkCreateDevice`, or `None` if no feature
    /// structs are required.
    pub fn c_structures(&self) -> Option<&[u8]> {
        if self.features.is_empty() {
            None
        } else {
            Some(self.update_lazy_structures())
        }
    }

    fn update_lazy_base_features(&self) -> &[vk::VkBool32] {
        // SAFETY: The only case where lazy_structures will be
        // modified is if it is None and the only way for that to
        // happen is if something modifies the requirements through a
        // mutable reference. If that is the case then at that point
        // there were no other references to the requirements so
        // nothing can be holding a reference to the lazy data.
        let base_features = unsafe {
            match &mut *self.lazy_base_features.get() {
                Some(data) => return &data.bools,
                option @ None => {
                    option.insert(LazyBaseFeatures {
                        bools: [0; N_PHYSICAL_DEVICE_FEATURES],
                    })
                },
            }
        };

        for (feature_num, &feature) in self.base_features.iter().enumerate() {
            base_features.bools[feature_num] = feature as vk::VkBool32;
        }

        &base_features.bools
    }

    /// Return a pointer to a `VkPhysicalDeviceFeatures` struct that
    /// can be passed to `vkCreateDevice`.
    pub fn c_base_features(&self) -> &vk::VkPhysicalDeviceFeatures {
        unsafe {
            &*self.update_lazy_base_features().as_ptr().cast()
        }
    }

    fn feature_extension(&self, extension_num: usize) -> &'static Extension {
        let default = &EXTENSIONS[extension_num];

        for (default_type, legacy) in LEGACY_EXTENSIONS.iter() {
            if *default_type == default.struct_type
                && self.explicit_extensions.contains(legacy.name())
            {
                return legacy;
            }
        }

        default
    }

    fn update_extensions(&mut self) {
        self.extensions.clone_from(&self.explicit_extensions);

        for &extension_num in self.features.keys() {
            let name = self.feature_extension(extension_num).name();
            self.extensions.insert(name.to_owned());
        }

        // SAFETY: Updating requirements requires a mutable reference, so no
        // references to the lazy data can remain. A legacy requirement can
        // change both the extension name and the feature structure's sType.
        unsafe {
            *self.lazy_extensions.get() = None;
            *self.lazy_structures.get() = None;
        }
    }

    /// Adds a requirement to the list of requirements.
    ///
    /// The name can be either a feature as written in the
    /// corresponding features struct or the name of an extension. If
    /// it is a feature it needs to be either the name of a field in
    /// the `VkPhysicalDeviceFeatures` struct or a field in any of the
    /// features structs of the extensions that vkrunner knows about.
    /// In the latter case the name of the corresponding extension
    /// will be automatically added as a requirement. Explicitly requesting a
    /// supported legacy extension selects its feature structure instead of the
    /// default extension, regardless of requirement order.
    pub fn add(&mut self, name: &str) {
        if let Some((extension_num, feature_num)) = find_feature(name) {
            let extension = &EXTENSIONS[extension_num];

            let features = self
                .features
                .entry(extension_num)
                .or_insert_with(|| {
                    vec![false; extension.features.len()].into_boxed_slice()
                });

            if !features[feature_num] {
                features[feature_num] = true;
                self.update_extensions();
            }
        } else if let Some(num) = find_base_feature(name) {
            if !self.base_features[num] {
                self.base_features[num] = true;
                // SAFETY: self is immutable so there should be no other
                // reference to the lazy data
                unsafe {
                    *self.lazy_structures.get() = None;
                }
            }
        } else {
            if self.explicit_extensions.insert(name.to_owned()) {
                self.update_extensions();
            }
        }
    }

    fn check_base_features(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice
    ) -> Result<(), Error> {
        let mut actual_features: [vk::VkBool32; N_BASE_FEATURES] =
            [0; N_BASE_FEATURES];

        unsafe {
            vkinst.vkGetPhysicalDeviceFeatures.unwrap()(
                device,
                actual_features.as_mut_ptr().cast()
            );
        }

        for (feature_num, &required) in self.base_features.iter().enumerate() {
            if required && actual_features[feature_num] == 0 {
                return Err(Error::MissingBaseFeature(feature_num));
            }
        }

        Ok(())
    }

    fn get_device_extensions(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice
    ) -> Result<HashSet::<String>, Error> {
        let mut property_count = 0u32;

        let res = unsafe {
            vkinst.vkEnumerateDeviceExtensionProperties.unwrap()(
                device,
                std::ptr::null(), // layerName
                &mut property_count as *mut u32,
                std::ptr::null_mut(), // properties
            )
        };

        if res != vk::VK_SUCCESS {
            return Err(Error::EnumerateDeviceExtensionPropertiesFailed);
        }

        let mut extensions = Vec::<vk::VkExtensionProperties>::with_capacity(
            property_count as usize
        );

        unsafe {
            let res = vkinst.vkEnumerateDeviceExtensionProperties.unwrap()(
                device,
                std::ptr::null(), // layerName
                &mut property_count as *mut u32,
                extensions.as_mut_ptr(),
            );

            if res != vk::VK_SUCCESS {
                return Err(Error::EnumerateDeviceExtensionPropertiesFailed);
            }

            // SAFETY: The FFI call to
            // vkEnumerateDeviceExtensionProperties should have filled
            // the extensions array with valid values so we can safely
            // set the length to the capacity we allocated earlier
            extensions.set_len(property_count as usize);
        };

        let mut extensions_set = HashSet::new();

        for extension in extensions.iter() {
            let name = &extension.extensionName;
            // Make sure it has a NULL terminator
            if let None = name.iter().find(|&&b| b == 0) {
                return Err(Error::ExtensionMissingNullTerminator);
            }
            // SAFETY: we just checked that the array has a null terminator
            let name = unsafe { CStr::from_ptr(name.as_ptr()) };
            let name = match name.to_str() {
                Err(_) => {
                    return Err(Error::ExtensionInvalidUtf8);
                },
                Ok(s) => s,
            };
            extensions_set.insert(name.to_owned());
        }

        Ok(extensions_set)
    }

    fn check_extensions(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice
    ) -> Result<(), Error> {
        if self.extensions.is_empty() {
            return Ok(());
        }

        let actual_extensions = self.get_device_extensions(vkinst, device)?;

        for extension in self.extensions.iter() {
            if !actual_extensions.contains(extension) {
                return Err(Error::MissingExtension(extension.to_string()));
            }
        }

        Ok(())
    }

    fn check_structures(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice
    ) -> Result<(), Error> {
        if self.features.is_empty() {
            return Ok(());
        }

        // If vkGetPhysicalDeviceFeatures2KHR isn’t available then we
        // can probably assume that none of the extensions are
        // available.
        let get_features = match vkinst.vkGetPhysicalDeviceFeatures2KHR {
            None => {
                // Find the first feature and report that as missing
                for (&extension, features) in self.features.iter() {
                    for (feature, &enabled) in features.iter().enumerate() {
                        if enabled {
                            return Err(Error::MissingFeature {
                                extension: self.feature_extension(extension).name(),
                                feature: EXTENSIONS[extension].features[feature],
                            });
                        }
                    }
                }
                unreachable!("Requirements::features should be empty if no \
                              features are required");
            },
            Some(func) => func,
        };

        let (mut actual_structures, offsets) = self.make_empty_structures();

        let mut features_query = vk::VkPhysicalDeviceFeatures2 {
            sType: vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2,
            pNext: actual_structures.as_mut_ptr().cast(),
            features: Default::default(),
        };

        unsafe {
            get_features(
                device,
                &mut features_query as *mut vk::VkPhysicalDeviceFeatures2,
            );
        }

        for (offset, extension_num) in offsets {
            let features = &self.features[&extension_num];

            for (feature_num, &feature) in features.iter().enumerate() {
                if !feature {
                    continue;
                }

                let feature_start =
                    offset
                    + mem::size_of::<vk::VkBool32>()
                    * feature_num;
                let feature_end =
                    feature_start + mem::size_of::<vk::VkBool32>();
                let actual_value = vk::VkBool32::from_ne_bytes(
                    actual_structures[feature_start..feature_end]
                        .try_into()
                        .unwrap()
                );

                if actual_value == 0 {
                    return Err(Error::MissingFeature {
                        extension: self.feature_extension(extension_num).name(),
                        feature: EXTENSIONS[extension_num].features[feature_num],
                    });
                }
            }
        }

        Ok(())
    }

    fn check_version(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice,
    ) -> Result<(), Error> {
        let actual_version = if self.version() >= make_version(1, 1, 0) {
            let mut subgroup_size_props = vk::VkPhysicalDeviceSubgroupSizeControlProperties {
                sType: vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_PROPERTIES,
                ..Default::default()
            };
            let mut props = vk::VkPhysicalDeviceProperties2 {
                sType: vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,
                pNext: std::ptr::addr_of_mut!(subgroup_size_props).cast(),
                ..Default::default()
            };

            unsafe {
                vkinst.vkGetPhysicalDeviceProperties2.unwrap()(
                    device,
                    &mut props as *mut vk::VkPhysicalDeviceProperties2,
                );
            }

            if let Some(size) = self.required_subgroup_size {
                let min = subgroup_size_props.minSubgroupSize;
                let max = subgroup_size_props.maxSubgroupSize;
                if size < min || size > max {
                    return Err(Error::RequiredSubgroupSizeInvalid {
                        size, min, max
                    });
                }
            }

            props.properties.apiVersion
        } else {
            let mut props = vk::VkPhysicalDeviceProperties::default();

            unsafe {
                vkinst.vkGetPhysicalDeviceProperties.unwrap()(
                    device,
                    &mut props as *mut vk::VkPhysicalDeviceProperties,
                );
            }

            props.apiVersion
        };

        if actual_version < self.version() {
            Err(Error::VersionTooLow {
                required_version: self.version(),
                actual_version,
            })
        } else {
            Ok(())
        }
    }

    fn optional_matches<T: PartialEq>(required: Option<T>, actual: T) -> bool {
        match required {
            Some(v) => v == actual,
            None => true,
        }
    }

    fn cooperative_matrix_req_matches_property(
        req: &CooperativeMatrix,
        prop: &vk::VkCooperativeMatrixPropertiesKHR,
    ) -> bool {
        Requirements::optional_matches(req.m_size, prop.MSize)
            && Requirements::optional_matches(req.n_size, prop.NSize)
            && Requirements::optional_matches(req.k_size, prop.KSize)
            && Requirements::optional_matches(req.a_type, prop.AType)
            && Requirements::optional_matches(req.b_type, prop.BType)
            && Requirements::optional_matches(req.c_type, prop.CType)
            && Requirements::optional_matches(req.result_type, prop.ResultType)
            && Requirements::optional_matches(
                req.saturating_accumulation,
                prop.saturatingAccumulation,
            )
            && Requirements::optional_matches(req.scope, prop.scope)
    }

    fn optional_matches_granularity(
        required: Option<u32>,
        granularity: u32,
        max_dimension: Option<u32>,
    ) -> bool {
        match required {
            Some(v) => {
                granularity != 0
                    && v % granularity == 0
                    && max_dimension.map_or(true, |max| v <= max)
            }
            None => true,
        }
    }

    fn cooperative_matrix_req_matches_flexible_property(
        req: &CooperativeMatrix,
        prop: &vk::VkCooperativeMatrixFlexibleDimensionsPropertiesNV,
        max_dimension: Option<u32>,
    ) -> bool {
        Requirements::optional_matches_granularity(
            req.m_size,
            prop.MGranularity,
            max_dimension,
        )
            && Requirements::optional_matches_granularity(
                req.n_size,
                prop.NGranularity,
                max_dimension,
            )
            && Requirements::optional_matches_granularity(
                req.k_size,
                prop.KGranularity,
                max_dimension,
            )
            && Requirements::optional_matches(req.a_type, prop.AType)
            && Requirements::optional_matches(req.b_type, prop.BType)
            && Requirements::optional_matches(req.c_type, prop.CType)
            && Requirements::optional_matches(req.result_type, prop.ResultType)
            && Requirements::optional_matches(
                req.saturating_accumulation,
                prop.saturatingAccumulation,
            )
            && Requirements::optional_matches(req.scope, prop.scope)
    }

    fn feature_is_required(&self, name: &str) -> bool {
        match find_feature(name) {
            Some((extension_num, feature_num)) => self
                .features
                .get(&extension_num)
                .map(|features| features[feature_num])
                .unwrap_or(false),
            None => false,
        }
    }

    fn cooperative_matrix_flexible_dimensions_max_dimension(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice,
    ) -> Option<u32> {
        let get_properties2 = vkinst.vkGetPhysicalDeviceProperties2?;

        let mut coop_mat2_props = vk::VkPhysicalDeviceCooperativeMatrix2PropertiesNV {
            sType: vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_COOPERATIVE_MATRIX_2_PROPERTIES_NV,
            ..Default::default()
        };
        let mut props = vk::VkPhysicalDeviceProperties2 {
            sType: vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2,
            pNext: ptr::addr_of_mut!(coop_mat2_props).cast(),
            ..Default::default()
        };

        unsafe {
            get_properties2(
                device,
                &mut props as *mut vk::VkPhysicalDeviceProperties2,
            );
        }

        Some(coop_mat2_props.cooperativeMatrixFlexibleDimensionsMaxDimension)
    }

    fn get_cooperative_matrix_flexible_dimension_properties(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice,
    ) -> Vec<vk::VkCooperativeMatrixFlexibleDimensionsPropertiesNV> {
        if !self.feature_is_required("cooperativeMatrixFlexibleDimensions") {
            return Vec::new();
        }

        let get_flexible_properties =
            match vkinst.vkGetPhysicalDeviceCooperativeMatrixFlexibleDimensionsPropertiesNV {
                Some(func) => func,
                None => return Vec::new(),
            };

        let mut count = 0u32;

        unsafe {
            get_flexible_properties(
                device,
                ptr::addr_of_mut!(count),
                ptr::null_mut(),
            );
        }

        let mut props = Vec::<vk::VkCooperativeMatrixFlexibleDimensionsPropertiesNV>::new();
        props.resize_with(count as usize, Default::default);

        for prop in &mut props {
            prop.sType =
                vk::VK_STRUCTURE_TYPE_COOPERATIVE_MATRIX_FLEXIBLE_DIMENSIONS_PROPERTIES_NV;
        }

        unsafe {
            get_flexible_properties(
                device,
                ptr::addr_of_mut!(count),
                props.as_mut_ptr(),
            );
        }

        props
    }

    fn check_cooperative_matrix(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice,
    ) -> Result<(), Error> {
        if self.cooperative_matrix_reqs.len() == 0 {
            return Ok(());
        }

        let mut count = 0u32;

        unsafe {
            vkinst.vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR.unwrap()(
                device,
                ptr::addr_of_mut!(count),
                ptr::null_mut(),
            );
        }

        let mut props = Vec::<vk::VkCooperativeMatrixPropertiesKHR>::new();
        props.resize_with(count as usize, Default::default);

        for prop in &mut props {
            prop.sType = vk::VK_STRUCTURE_TYPE_COOPERATIVE_MATRIX_PROPERTIES_KHR;
        }

        unsafe {
            vkinst.vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR.unwrap()(
                device,
                ptr::addr_of_mut!(count),
                props.as_mut_ptr(),
            );
        }

        let flexible_props =
            self.get_cooperative_matrix_flexible_dimension_properties(vkinst, device);
        let max_flexible_dimension = if flexible_props.is_empty() {
            None
        } else {
            self.cooperative_matrix_flexible_dimensions_max_dimension(vkinst, device)
        };

        for req in &self.cooperative_matrix_reqs {
            let found = props.iter().any(|prop| {
                Requirements::cooperative_matrix_req_matches_property(req, prop)
            }) || flexible_props.iter().any(|prop| {
                Requirements::cooperative_matrix_req_matches_flexible_property(
                    req,
                    prop,
                    max_flexible_dimension,
                )
            });

            if !found {
                return Err(Error::MissingCooperativeMatrixProperties(
                    req.line.clone(),
                ));
            }
        }

        Ok(())
    }

    pub fn check(
        &self,
        vkinst: &vulkan_funcs::Instance,
        device: vk::VkPhysicalDevice
    ) -> Result<(), Error> {
        self.check_base_features(vkinst, device)?;
        self.check_extensions(vkinst, device)?;
        self.check_structures(vkinst, device)?;
        self.check_version(vkinst, device)?;
        self.check_cooperative_matrix(vkinst, device)?;

        Ok(())
    }
}

// Looks for a feature with the given name. If found it returns the
// index of the extension it was found in and the index of the feature
// name.
fn find_feature(name: &str) -> Option<(usize, usize)> {
    for (extension_num, extension) in EXTENSIONS.iter().enumerate() {
        for (feature_num, &feature) in extension.features.iter().enumerate() {
            if feature == name {
                return Some((extension_num, feature_num));
            }
        }
    }

    None
}

fn find_base_feature(name: &str) -> Option<usize> {
    BASE_FEATURES.iter().position(|&f| f == name)
}

impl PartialEq for Requirements {
    fn eq(&self, other: &Requirements) -> bool {
        self.version == other.version
            && self.extensions == other.extensions
            && self.features == other.features
            && self.base_features == other.base_features
            && self.required_subgroup_size == other.required_subgroup_size
    }
}

impl Eq for Requirements {
}

// Manual implementation of clone to avoid copying the lazy state
impl Clone for Requirements {
    fn clone(&self) -> Requirements {
        Requirements {
            version: self.version,
            explicit_extensions: self.explicit_extensions.clone(),
            extensions: self.extensions.clone(),
            features: self.features.clone(),
            base_features: self.base_features.clone(),
            required_subgroup_size: self.required_subgroup_size,
            lazy_extensions: UnsafeCell::new(None),
            lazy_structures: UnsafeCell::new(None),
            lazy_base_features: UnsafeCell::new(None),
            cooperative_matrix_reqs: self.cooperative_matrix_reqs.clone(),
        }
    }

    fn clone_from(&mut self, source: &Requirements) {
        self.version = source.version;
        self.explicit_extensions.clone_from(&source.explicit_extensions);
        self.extensions.clone_from(&source.extensions);
        self.features.clone_from(&source.features);
        self.base_features.clone_from(&source.base_features);
        self.required_subgroup_size = source.required_subgroup_size;
        self.cooperative_matrix_reqs.clone_from(&source.cooperative_matrix_reqs);
        // SAFETY: self is immutable so there should be no other
        // reference to the lazy data
        unsafe {
            *self.lazy_extensions.get() = None;
            *self.lazy_structures.get() = None;
            *self.lazy_base_features.get() = None;
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use std::ffi::{c_char, c_void};
    use crate::fake_vulkan;

    fn get_struct_type(structure: &[u8]) -> vk::VkStructureType {
        let slice = &structure[0..mem::size_of::<vk::VkStructureType>()];
        let mut bytes = [0; mem::size_of::<vk::VkStructureType>()];
        bytes.copy_from_slice(slice);
        vk::VkStructureType::from_ne_bytes(bytes)
    }

    fn get_next_structure(structure: &[u8]) -> &[u8] {
        let slice = &structure[
            NEXT_PTR_OFFSET..NEXT_PTR_OFFSET + mem::size_of::<usize>()
        ];
        let mut bytes = [0; mem::size_of::<usize>()];
        bytes.copy_from_slice(slice);
        let pointer = usize::from_ne_bytes(bytes);
        let offset = pointer - structure.as_ptr() as usize;
        &structure[offset..]
    }

    fn find_bools_for_extension<'a, 'b>(
        mut structures: &'a [u8],
        extension: &'b Extension
    ) -> &'a [vk::VkBool32] {
        while !structures.is_empty() {
            let struct_type = get_struct_type(structures);

            if struct_type == extension.struct_type {
                unsafe {
                    let bools_ptr = structures
                        .as_ptr()
                        .add(FIRST_FEATURE_OFFSET);
                    return std::slice::from_raw_parts(
                        bools_ptr as *const vk::VkBool32,
                        extension.features.len()
                    );
                }
            }

            structures = get_next_structure(structures);
        }

        unreachable!("No structure found for extension “{}”", extension.name());
    }

    unsafe fn extension_in_c_extensions(
        reqs: &mut Requirements,
        ext: &str
    ) -> bool {
        for &p in reqs.c_extensions().iter() {
            if CStr::from_ptr(p as *const c_char).to_str().unwrap() == ext {
                return true;
            }
        }

        false
    }

    #[test]
    fn test_all_features() {
        let mut reqs = Requirements::new();

        for extension in EXTENSIONS.iter() {
            for feature in extension.features.iter() {
                reqs.add(feature);
            }
        }

        for feature in BASE_FEATURES.iter() {
            reqs.add(feature);
        }

        for (extension_num, extension) in EXTENSIONS.iter().enumerate() {
            // All of the extensions should be in the set
            assert!(reqs.extensions.contains(extension.name()));
            // All of the features of every extension should be true
            assert!(reqs.features[&extension_num].iter().all(|&b| b));
        }

        // All of the base features should be enabled
        assert!(reqs.base_features.iter().all(|&b| b));

        let base_features = reqs.c_base_features();

        assert_eq!(base_features.robustBufferAccess, 1);
        assert_eq!(base_features.fullDrawIndexUint32, 1);
        assert_eq!(base_features.imageCubeArray, 1);
        assert_eq!(base_features.independentBlend, 1);
        assert_eq!(base_features.geometryShader, 1);
        assert_eq!(base_features.tessellationShader, 1);
        assert_eq!(base_features.sampleRateShading, 1);
        assert_eq!(base_features.dualSrcBlend, 1);
        assert_eq!(base_features.logicOp, 1);
        assert_eq!(base_features.multiDrawIndirect, 1);
        assert_eq!(base_features.drawIndirectFirstInstance, 1);
        assert_eq!(base_features.depthClamp, 1);
        assert_eq!(base_features.depthBiasClamp, 1);
        assert_eq!(base_features.fillModeNonSolid, 1);
        assert_eq!(base_features.depthBounds, 1);
        assert_eq!(base_features.wideLines, 1);
        assert_eq!(base_features.largePoints, 1);
        assert_eq!(base_features.alphaToOne, 1);
        assert_eq!(base_features.multiViewport, 1);
        assert_eq!(base_features.samplerAnisotropy, 1);
        assert_eq!(base_features.textureCompressionETC2, 1);
        assert_eq!(base_features.textureCompressionASTC_LDR, 1);
        assert_eq!(base_features.textureCompressionBC, 1);
        assert_eq!(base_features.occlusionQueryPrecise, 1);
        assert_eq!(base_features.pipelineStatisticsQuery, 1);
        assert_eq!(base_features.vertexPipelineStoresAndAtomics, 1);
        assert_eq!(base_features.fragmentStoresAndAtomics, 1);
        assert_eq!(base_features.shaderTessellationAndGeometryPointSize, 1);
        assert_eq!(base_features.shaderImageGatherExtended, 1);
        assert_eq!(base_features.shaderStorageImageExtendedFormats, 1);
        assert_eq!(base_features.shaderStorageImageMultisample, 1);
        assert_eq!(base_features.shaderStorageImageReadWithoutFormat, 1);
        assert_eq!(base_features.shaderStorageImageWriteWithoutFormat, 1);
        assert_eq!(base_features.shaderUniformBufferArrayDynamicIndexing, 1);
        assert_eq!(base_features.shaderSampledImageArrayDynamicIndexing, 1);
        assert_eq!(base_features.shaderStorageBufferArrayDynamicIndexing, 1);
        assert_eq!(base_features.shaderStorageImageArrayDynamicIndexing, 1);
        assert_eq!(base_features.shaderClipDistance, 1);
        assert_eq!(base_features.shaderCullDistance, 1);
        assert_eq!(base_features.shaderFloat64, 1);
        assert_eq!(base_features.shaderInt64, 1);
        assert_eq!(base_features.shaderInt16, 1);
        assert_eq!(base_features.shaderResourceResidency, 1);
        assert_eq!(base_features.shaderResourceMinLod, 1);
        assert_eq!(base_features.sparseBinding, 1);
        assert_eq!(base_features.sparseResidencyBuffer, 1);
        assert_eq!(base_features.sparseResidencyImage2D, 1);
        assert_eq!(base_features.sparseResidencyImage3D, 1);
        assert_eq!(base_features.sparseResidency2Samples, 1);
        assert_eq!(base_features.sparseResidency4Samples, 1);
        assert_eq!(base_features.sparseResidency8Samples, 1);
        assert_eq!(base_features.sparseResidency16Samples, 1);
        assert_eq!(base_features.sparseResidencyAliased, 1);
        assert_eq!(base_features.variableMultisampleRate, 1);
        assert_eq!(base_features.inheritedQueries, 1);

        // All of the values should be set in the C structs
        for extension in EXTENSIONS.iter() {
            let structs = reqs.c_structures().unwrap();

            assert!(
                find_bools_for_extension(structs, extension)
                    .iter()
                    .all(|&b| b == 1)
            );

            assert!(unsafe { &*reqs.lazy_structures.get() }.is_some());
        }

        // All of the extensions should be in the c_extensions
        for extension in EXTENSIONS.iter() {
            assert!(unsafe {
                extension_in_c_extensions(&mut reqs, extension.name())
            });
            assert!(unsafe { &*reqs.lazy_extensions.get() }.is_some());
        }

        // Sanity check that a made-up extension isn’t in c_extensions
        assert!(!unsafe {
            extension_in_c_extensions(&mut reqs, "not_a_real_ext")
        });
    }

    #[test]
    fn test_buffer_device_address_variants() {
        let (extension_num, _) = find_feature("bufferDeviceAddress").unwrap();
        let default = &EXTENSIONS[extension_num];
        let legacy = &LEGACY_EXTENSIONS.iter().find(|(kind, _)| {
            *kind == default.struct_type
        }).unwrap().1;

        for requested in [None, Some(default), Some(legacy)] {
            for extension_first in [false, true] {
                for (feature_num, feature) in default.features.iter().enumerate() {
                    let mut reqs = Requirements::new();
                    if extension_first {
                        if let Some(extension) = requested {
                            reqs.add(extension.name());
                        }
                    }
                    reqs.add(feature);
                    // Materialize both caches before a later extension can
                    // change the selected variant.
                    reqs.c_extensions();
                    reqs.c_structures();
                    if !extension_first {
                        if let Some(extension) = requested {
                            reqs.add(extension.name());
                        }
                    }

                    let selected = requested.unwrap_or(default);
                    assert_eq!(reqs.c_extensions().len(), 1);
                    assert!(unsafe {
                        extension_in_c_extensions(&mut reqs, selected.name())
                    });
                    let structures = reqs.c_structures().unwrap();
                    assert_eq!(structures.len(), selected.struct_size);
                    assert_eq!(get_struct_type(structures), selected.struct_type);
                    assert_eq!(find_bools_for_extension(structures, selected),
                               (0..default.features.len()).map(|i| {
                                   (i == feature_num) as vk::VkBool32
                               }).collect::<Vec<_>>());
                }
            }
        }
    }

    #[test]
    fn test_buffer_device_address_clone() {
        for clone_from in [false, true] {
            let mut source = Requirements::new();
            source.add("bufferDeviceAddress");
            source.add("VK_EXT_buffer_device_address");
            source.c_extensions();
            source.c_structures();
            let mut cloned = if clone_from {
                let mut target = Requirements::new();
                target.add("bufferDeviceAddressMultiDevice");
                target.c_extensions();
                target.c_structures();
                target.clone_from(&source);
                target
            } else {
                source.clone()
            };
            assert_eq!(cloned, source);
            cloned.add("bufferDeviceAddressCaptureReplay");
            assert_eq!(cloned.c_extensions().len(), 1);
            assert!(unsafe {
                extension_in_c_extensions(&mut cloned, "VK_EXT_buffer_device_address")
            });
            assert_eq!(get_struct_type(cloned.c_structures().unwrap()),
                       vk::VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES_EXT);
        }
    }

    #[test]
    fn test_buffer_device_address_explicit_extensions() {
        for ext_first in [false, true] {
            let mut reqs = Requirements::new();
            reqs.add("bufferDeviceAddress");
            for name in if ext_first {
                ["VK_EXT_buffer_device_address", "VK_KHR_buffer_device_address"]
            } else {
                ["VK_KHR_buffer_device_address", "VK_EXT_buffer_device_address"]
            } {
                reqs.add(name);
            }
            // Do not silently discard either explicitly requested extension.
            assert_eq!(reqs.c_extensions().len(), 2);
            for name in ["VK_EXT_buffer_device_address", "VK_KHR_buffer_device_address"] {
                assert!(unsafe { extension_in_c_extensions(&mut reqs, name) });
            }
        }
    }

    #[test]
    fn test_check_buffer_device_address() {
        for legacy in [false, true] {
            for feature in ["bufferDeviceAddress", "bufferDeviceAddressCaptureReplay",
                            "bufferDeviceAddressMultiDevice"] {
                let mut data = FakeVulkanData::new();
                let mut reqs = Requirements::new();
                let extension = if legacy {
                    "VK_EXT_buffer_device_address"
                } else {
                    "VK_KHR_buffer_device_address"
                };
                reqs.add(feature);
                if legacy {
                    reqs.add(extension);
                }
                data.fake_vulkan.physical_devices[0].add_extension(extension);
                let expected = format!(
                    "Missing required feature “{}” from extension “{}”", feature, extension,
                );
                assert_eq!(reqs.check(&data.vkinst, data.device).unwrap_err().to_string(),
                           expected);

                let device = &mut data.fake_vulkan.physical_devices[0];
                if legacy {
                    device.buffer_device_address_ext.bufferDeviceAddress = vk::VK_TRUE;
                    device.buffer_device_address_ext.bufferDeviceAddressCaptureReplay = vk::VK_TRUE;
                    device.buffer_device_address_ext.bufferDeviceAddressMultiDevice = vk::VK_TRUE;
                } else {
                    device.buffer_device_address.bufferDeviceAddress = vk::VK_TRUE;
                    device.buffer_device_address.bufferDeviceAddressCaptureReplay = vk::VK_TRUE;
                    device.buffer_device_address.bufferDeviceAddressMultiDevice = vk::VK_TRUE;
                }
                // The other extension and feature structure remain unsupported.
                assert!(reqs.check(&data.vkinst, data.device).is_ok());
                data.vkinst.vkGetPhysicalDeviceFeatures2KHR = None;
                assert_eq!(reqs.check(&data.vkinst, data.device).unwrap_err().to_string(),
                           expected);
                data.fake_vulkan.physical_devices[0].extensions.clear();
                assert!(matches!(reqs.check(&data.vkinst, data.device),
                                Err(Error::MissingExtension(name)) if name == extension));
            }
        }
    }

    #[test]
    fn test_version() {
        let mut reqs = Requirements::new();
        reqs.add_version(2, 1, 5);
        assert_eq!(reqs.version(), 0x801005);
    }

    #[test]
    fn test_empty() {
        let reqs = Requirements::new();

        assert!(unsafe { &*reqs.lazy_extensions.get() }.is_none());
        assert!(unsafe { &*reqs.lazy_structures.get() }.is_none());

        let base_features_ptr = reqs.c_base_features()
            as *const vk::VkPhysicalDeviceFeatures
            as *const vk::VkBool32;

        unsafe {
            let base_features = std::slice::from_raw_parts(
                base_features_ptr,
                N_BASE_FEATURES
            );

            assert!(base_features.iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn test_eq() {
        let mut reqs_a = Requirements::new();
        let mut reqs_b = Requirements::new();

        assert_eq!(reqs_a, reqs_b);

        reqs_a.add("advancedBlendCoherentOperations");
        assert_ne!(reqs_a, reqs_b);

        reqs_b.add("advancedBlendCoherentOperations");
        assert_eq!(reqs_a, reqs_b);

        // Getting the C data shouldn’t affect the equality
        reqs_a.c_structures();
        reqs_a.c_base_features();
        reqs_a.c_extensions();

        assert_eq!(reqs_a, reqs_b);

        // The order of adding shouldn’t matter
        reqs_a.add("fake_extension");
        reqs_a.add("another_fake_extension");

        reqs_b.add("another_fake_extension");
        reqs_b.add("fake_extension");

        assert_eq!(reqs_a, reqs_b);

        reqs_a.add("wideLines");
        assert_ne!(reqs_a, reqs_b);

        reqs_b.add("wideLines");
        assert_eq!(reqs_a, reqs_b);

        reqs_a.add_version(3, 1, 2);
        assert_ne!(reqs_a, reqs_b);

        reqs_b.add_version(3, 1, 2);
        assert_eq!(reqs_a, reqs_b);
    }

    #[test]
    fn test_clone() {
        let mut reqs = Requirements::new();

        reqs.add("wideLines");
        reqs.add("fake_extension");
        reqs.add("advancedBlendCoherentOperations");
        assert_eq!(reqs.clone(), reqs);

        assert!(unsafe { &*reqs.lazy_structures.get() }.is_none());
        assert_eq!(reqs.c_extensions().len(), 2);
        assert_eq!(reqs.c_base_features().wideLines, 1);

        let empty = Requirements::new();

        reqs.clone_from(&empty);

        assert!(unsafe { &*reqs.lazy_structures.get() }.is_none());
        assert_eq!(reqs.c_extensions().len(), 0);
        assert_eq!(reqs.c_base_features().wideLines, 0);

        assert_eq!(reqs, empty);
    }

    struct FakeVulkanData {
        fake_vulkan: Box<fake_vulkan::FakeVulkan>,
        _vklib: vulkan_funcs::Library,
        vkinst: vulkan_funcs::Instance,
        instance: vk::VkInstance,
        device: vk::VkPhysicalDevice,
    }

    impl FakeVulkanData {
        fn new() -> FakeVulkanData {
            let mut fake_vulkan = fake_vulkan::FakeVulkan::new();

            fake_vulkan.physical_devices.push(Default::default());

            fake_vulkan.set_override();
            let vklib = vulkan_funcs::Library::new().unwrap();

            let mut instance = std::ptr::null_mut();

            unsafe {
                let res = vklib.vkCreateInstance.unwrap()(
                    std::ptr::null(), // pCreateInfo
                    std::ptr::null(), // pAllocator
                    std::ptr::addr_of_mut!(instance),
                );
                assert_eq!(res, vk::VK_SUCCESS);
            }

            extern "C" fn get_instance_proc(
                func_name: *const c_char,
                user_data: *const c_void,
            ) -> *const c_void {
                unsafe {
                    let fake_vulkan =
                        &*user_data.cast::<fake_vulkan::FakeVulkan>();
                    std::mem::transmute(
                        fake_vulkan.get_function(func_name.cast())
                    )
                }
            }

            let vkinst = unsafe {
                vulkan_funcs::Instance::new(
                    get_instance_proc,
                    fake_vulkan.as_ref()
                        as *const fake_vulkan::FakeVulkan
                        as *const c_void,
                )
            };

            let mut device = std::ptr::null_mut();

            unsafe {
                let mut count = 1;
                let res = vkinst.vkEnumeratePhysicalDevices.unwrap()(
                    instance,
                    std::ptr::addr_of_mut!(count),
                    std::ptr::addr_of_mut!(device),
                );

                assert_eq!(res, vk::VK_SUCCESS);
            }

            FakeVulkanData {
                fake_vulkan,
                _vklib: vklib,
                vkinst,
                instance,
                device,
            }
        }
    }

    impl Drop for FakeVulkanData {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                unsafe {
                    self.vkinst.vkDestroyInstance.unwrap()(
                        self.instance,
                        std::ptr::null(), // allocator
                    );
                }
            }
        }
    }

    fn check_base_features<'a>(
        reqs: &'a Requirements,
        features: &vk::VkPhysicalDeviceFeatures
    ) -> Result<(), Error> {
        let mut data = FakeVulkanData::new();

        data.fake_vulkan.physical_devices[0].features = features.clone();

        reqs.check(&data.vkinst, data.device)
    }

    #[test]
    fn test_check_base_features() {
        let mut features = Default::default();

        assert!(matches!(
            check_base_features(&Requirements::new(), &features),
            Ok(()),
        ));

        features.geometryShader = vk::VK_TRUE;

        assert!(matches!(
            check_base_features(&Requirements::new(), &features),
            Ok(()),
        ));

        let mut reqs = Requirements::new();
        reqs.add("geometryShader");
        assert!(matches!(
            check_base_features(&reqs, &features),
            Ok(()),
        ));

        reqs.add("depthBounds");
        match check_base_features(&reqs, &features) {
            Ok(()) => unreachable!("Requirements::check was supposed to fail"),
            Err(e) => {
                assert!(matches!(e, Error::MissingBaseFeature(_)));
                assert_eq!(
                    e.to_string(),
                    "Missing required feature: depthBounds"
                );
                assert_eq!(e.result(), result::Result::Skip);
            },
        }
    }

    #[test]
    fn test_check_extensions() {
        let mut data = FakeVulkanData::new();
        let mut reqs = Requirements::new();

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));

        reqs.add("fake_extension");

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected extensions check to fail"),
            Err(e) => {
                assert!(matches!(
                    e,
                    Error::MissingExtension(_),
                ));
                assert_eq!(
                    e.to_string(),
                    "Missing required extension: fake_extension"
                );
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        data.fake_vulkan.physical_devices[0].add_extension("fake_extension");

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));

        // Add an extension via a feature
        reqs.add("multiviewGeometryShader");

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected extensions check to fail"),
            Err(e) => {
                assert!(matches!(
                    e,
                    Error::MissingExtension(_)
                ));
                assert_eq!(
                    e.to_string(),
                    "Missing required extension: VK_KHR_multiview",
                );
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        data.fake_vulkan.physical_devices[0].add_extension("VK_KHR_multiview");

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected extensions check to fail"),
            Err(e) => {
                assert!(matches!(
                    e,
                    Error::MissingFeature { .. },
                ));
                assert_eq!(
                    e.to_string(),
                    "Missing required feature “multiviewGeometryShader” from \
                     extension “VK_KHR_multiview”",
                );
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        // Make an unterminated UTF-8 character
        let extension_name = &mut data
            .fake_vulkan
            .physical_devices[0]
            .extensions[0]
            .extensionName;
        extension_name[0] = -1i8 as c_char;
        extension_name[1] = 0;

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected extensions check to fail"),
            Err(e) => {
                assert_eq!(
                    e.to_string(),
                    "Invalid UTF-8 in string returned from \
                     vkEnumerateDeviceExtensionProperties"
                );
                assert!(matches!(e, Error::ExtensionInvalidUtf8));
                assert_eq!(e.result(), result::Result::Fail);
            },
        };

        // No null-terminator in the extension
        extension_name.fill(32);

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected extensions check to fail"),
            Err(e) => {
                assert_eq!(
                    e.to_string(),
                    "NULL terminator missing in string returned from \
                     vkEnumerateDeviceExtensionProperties"
                );
                assert!(matches!(e, Error::ExtensionMissingNullTerminator));
                assert_eq!(e.result(), result::Result::Fail);
            },
        };
    }

    #[test]
    fn test_check_structures() {
        let mut data = FakeVulkanData::new();
        let mut reqs = Requirements::new();

        reqs.add("multiview");
        data.fake_vulkan.physical_devices[0].add_extension("VK_KHR_multiview");

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected features check to fail"),
            Err(e) => {
                assert_eq!(
                    e.to_string(),
                    "Missing required feature “multiview” \
                     from extension “VK_KHR_multiview”",
                );
                assert!(matches!(
                    e,
                    Error::MissingFeature { .. },
                ));
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        data.fake_vulkan.physical_devices[0].multiview.multiview = vk::VK_TRUE;

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));

        reqs.add("shaderBufferInt64Atomics");
        data.fake_vulkan.physical_devices[0].add_extension(
            "VK_KHR_shader_atomic_int64"
        );

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected features check to fail"),
            Err(e) => {
                assert_eq!(
                    e.to_string(),
                    "Missing required feature “shaderBufferInt64Atomics” \
                     from extension “VK_KHR_shader_atomic_int64”",
                );
                assert!(matches!(
                    e,
                    Error::MissingFeature { .. },
                ));
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        data.fake_vulkan
            .physical_devices[0]
            .shader_atomic
            .shaderBufferInt64Atomics =
            vk::VK_TRUE;

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));
    }

    #[test]
    fn test_check_cooperative_matrix_flexible_dimensions() {
        let mut data = FakeVulkanData::new();
        let mut reqs = Requirements::new();

        reqs.add("VK_KHR_cooperative_matrix");
        reqs.add("cooperativeMatrix");
        reqs.add_cooperative_matrix_req(CooperativeMatrix {
            m_size: Some(24),
            n_size: Some(32),
            k_size: Some(12),
            a_type: Some(vk::VK_COMPONENT_TYPE_FLOAT32_KHR),
            b_type: Some(vk::VK_COMPONENT_TYPE_FLOAT32_KHR),
            c_type: Some(vk::VK_COMPONENT_TYPE_FLOAT32_KHR),
            result_type: Some(vk::VK_COMPONENT_TYPE_FLOAT32_KHR),
            saturating_accumulation: Some(vk::VK_FALSE),
            scope: Some(vk::VK_SCOPE_SUBGROUP_KHR),
            line: "m=24 n=32 k=12 a=float b=float c=float result=float".to_string(),
        });

        let device = &mut data.fake_vulkan.physical_devices[0];
        device.add_extension("VK_KHR_cooperative_matrix");
        device.add_extension("VK_NV_cooperative_matrix2");
        device.cooperative_matrix_features.cooperativeMatrix = vk::VK_TRUE;
        device.cooperative_matrix2_features.cooperativeMatrixFlexibleDimensions =
            vk::VK_TRUE;
        device.cooperative_matrix2_properties
            .cooperativeMatrixFlexibleDimensionsMaxDimension = 64;
        device.cooperative_matrix_flexible_dimensions.push(
            vk::VkCooperativeMatrixFlexibleDimensionsPropertiesNV {
                MGranularity: 8,
                NGranularity: 16,
                KGranularity: 4,
                AType: vk::VK_COMPONENT_TYPE_FLOAT32_KHR,
                BType: vk::VK_COMPONENT_TYPE_FLOAT32_KHR,
                CType: vk::VK_COMPONENT_TYPE_FLOAT32_KHR,
                ResultType: vk::VK_COMPONENT_TYPE_FLOAT32_KHR,
                saturatingAccumulation: vk::VK_FALSE,
                scope: vk::VK_SCOPE_SUBGROUP_KHR,
                ..Default::default()
            },
        );

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("flexible dimensions were not enabled"),
            Err(e) => assert!(matches!(
                e,
                Error::MissingCooperativeMatrixProperties(_),
            )),
        };

        reqs.add("cooperativeMatrixFlexibleDimensions");

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));

        data.fake_vulkan.physical_devices[0]
            .cooperative_matrix2_properties
            .cooperativeMatrixFlexibleDimensionsMaxDimension = 16;

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("cooperative matrix dimensions exceed max"),
            Err(e) => assert!(matches!(
                e,
                Error::MissingCooperativeMatrixProperties(_),
            )),
        };

        data.fake_vulkan.physical_devices[0]
            .cooperative_matrix2_properties
            .cooperativeMatrixFlexibleDimensionsMaxDimension = 64;
        data.fake_vulkan.physical_devices[0]
            .cooperative_matrix_flexible_dimensions[0].MGranularity = 7;

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("m_size 24 is not divisible by granularity 7"),
            Err(e) => assert!(matches!(
                e,
                Error::MissingCooperativeMatrixProperties(_),
            )),
        };

        data.fake_vulkan.physical_devices[0]
            .cooperative_matrix_flexible_dimensions[0].MGranularity = 8;
        data.fake_vulkan.physical_devices[0]
            .cooperative_matrix_flexible_dimensions[0].AType =
            vk::VK_COMPONENT_TYPE_FLOAT16_KHR;

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("AType mismatch should fail"),
            Err(e) => assert!(matches!(
                e,
                Error::MissingCooperativeMatrixProperties(_),
            )),
        };
    }

    #[test]
    fn test_check_version() {
        let mut data = FakeVulkanData::new();
        let mut reqs = Requirements::new();

        reqs.add_version(1, 2, 0);
        data.fake_vulkan.physical_devices[0].properties.apiVersion =
            make_version(1, 1, 0);

        match reqs.check(&data.vkinst, data.device) {
            Ok(()) => unreachable!("expected version check to fail"),
            Err(e) => {
                // The check will report that the version is 1.0.0
                // because vkEnumerateInstanceVersion is not available
                assert_eq!(
                    e.to_string(),
                    "Vulkan API version 1.2.0 required but the driver \
                     reported 1.1.0",
                );
                assert!(matches!(
                    e,
                    Error::VersionTooLow { .. },
                ));
                assert_eq!(e.result(), result::Result::Skip);
            },
        };

        // Set a valid version
        data.fake_vulkan.physical_devices[0].properties.apiVersion =
            make_version(1, 3, 0);

        assert!(matches!(
            reqs.check(&data.vkinst, data.device),
            Ok(()),
        ));
    }
}
