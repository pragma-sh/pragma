//! The real `pragma-server` binary serves as its own whiteboard render helper:
//! `pragma-server --render-whiteboard` renders the scene on stdin in a one-shot
//! child, so a V8 abort kills only that child, never the server.

use std::path::PathBuf;

use pragma_core::whiteboard_render::{RenderError, WhiteboardRenderer};

const SCENE: &str = r##"{"type":"excalidraw","version":2,"source":"pragma","elements":[{"id":"r","type":"rectangle","x":0,"y":0,"width":80,"height":40,"angle":0,"strokeColor":"#000000","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":1,"opacity":100,"groupIds":[],"frameId":null,"roundness":null,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"boundElements":null,"updated":0,"link":null,"locked":false}],"appState":{"viewBackgroundColor":"#ffffff"},"files":{}}"##;

fn server_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pragma-server"))
}

#[test]
fn server_binary_renders_a_whiteboard_in_helper_mode() {
    let renderer = WhiteboardRenderer::command(server_binary(), []);
    let png = renderer.render_png(SCENE, false).expect("helper render");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let dark = renderer
        .render_png(SCENE, true)
        .expect("dark helper render");
    assert_ne!(png, dark);
}

#[test]
fn server_binary_reports_a_bad_scene_as_a_failure() {
    let error = WhiteboardRenderer::command(server_binary(), [])
        .render_png("{not a scene", false)
        .expect_err("bad scene");
    assert!(matches!(error, RenderError::Failed(_)), "{error:?}");
}
