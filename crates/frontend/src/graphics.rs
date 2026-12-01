//! What draws the windows: the GPU, or the processor in its place.

#[cxx::bridge]
mod ffi {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qqmlapplicationengine.h");
        type QQmlApplicationEngine = cxx_qt_lib::QQmlApplicationEngine;

        include!("plusysmon/cpp/graphics.h");
        fn report_renderer(engine: Pin<&mut QQmlApplicationEngine>);
    }
}

pub use ffi::report_renderer;

/// Whether a `GL_RENDERER` is one that draws on the processor, as Mesa falls
/// back to when the GPU's driver won't have it (after a driver update, until
/// the next restart).
pub fn is_software_renderer(name: &str) -> bool {
    let name = name.to_lowercase();
    ["llvmpipe", "softpipe", "software rasterizer", "swiftshader"]
        .iter()
        .any(|known| name.contains(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_renderers_that_run_on_the_processor() {
        for name in [
            "llvmpipe (LLVM 23.1.5, 256 bits)",
            "softpipe",
            "Software Rasterizer",
            "Google SwiftShader",
            "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)",
            "zink Vulkan 1.4(llvmpipe (LLVM 23.1.5, 256 bits) (MESA_LLVMPIPE))",
        ] {
            assert!(is_software_renderer(name), "{name}");
        }
    }

    #[test]
    fn leaves_gpus_alone() {
        for name in [
            "NVIDIA GeForce RTX 5070 Ti/PCIe/SSE2",
            "AMD Radeon RX 7800 XT (radeonsi, navi32, LLVM 23.1.5, DRM 3.64)",
            "Mesa Intel(R) UHD Graphics 770 (ADL-S GT1)",
            "V3D 7.1.7.0",
            "zink Vulkan 1.4(NVIDIA GeForce RTX 5070 Ti (NVIDIA_PROPRIETARY))",
            "",
        ] {
            assert!(!is_software_renderer(name), "{name}");
        }
    }
}
