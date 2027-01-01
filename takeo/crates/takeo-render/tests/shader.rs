//! The shader is only compiled for the machine that runs it, so the other systems' translations are checked here.

use naga::back::{hlsl, msl};
use naga::valid::{Capabilities, ValidationFlags, Validator};

#[test]
fn the_shader_translates_for_windows_and_macos() {
    let module = naga::front::wgsl::parse_str(include_str!("../src/shader.wgsl")).expect("valid WGSL");
    let info = Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .expect("sound");
    for shader_model in [hlsl::ShaderModel::V5_1, hlsl::ShaderModel::V6_0] {
        let mut out = String::new();
        let options = hlsl::Options {
            shader_model,
            fake_missing_bindings: true,
            ..Default::default()
        };
        let pipeline = hlsl::PipelineOptions::default();
        hlsl::Writer::new(&mut out, &options, &pipeline)
            .write(&module, &info, None)
            .expect("HLSL");
        assert!(out.contains("fs_tilt") && out.contains("SampleGrad"));
    }
    let options = msl::Options {
        lang_version: (2, 4),
        fake_missing_bindings: true,
        ..Default::default()
    };
    let (out, _) = msl::write_string(&module, &info, &options, &Default::default()).expect("MSL");
    assert!(out.contains("fs_tilt"));
}
