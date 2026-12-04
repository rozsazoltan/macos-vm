// SPDX-License-Identifier: AGPL-3.0-or-later
use anyhow::{Context, Result};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{ResizeDirection, WindowBuilder};
use wry::WebViewBuilder;
use wry::http::Request;

enum UserEvent {
    Minimize,
    Maximize,
    Drag,
    Close,
    Resize(ResizeDirection),
}

pub fn run(url: &str) -> Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("macos-vm")
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1100.0, 720.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .build(&event_loop)
        .context("cannot create the app window")?;
    let proxy = event_loop.create_proxy();
    let _webview = WebViewBuilder::new()
        .with_url(url)
        .with_ipc_handler(move |request: Request<String>| {
            let _ = match request.body().as_str() {
                "minimize" => proxy.send_event(UserEvent::Minimize),
                "maximize" => proxy.send_event(UserEvent::Maximize),
                "drag" => proxy.send_event(UserEvent::Drag),
                "close" => proxy.send_event(UserEvent::Close),
                "resize:North" => proxy.send_event(UserEvent::Resize(ResizeDirection::North)),
                "resize:South" => proxy.send_event(UserEvent::Resize(ResizeDirection::South)),
                "resize:East" => proxy.send_event(UserEvent::Resize(ResizeDirection::East)),
                "resize:West" => proxy.send_event(UserEvent::Resize(ResizeDirection::West)),
                "resize:NorthEast" => {
                    proxy.send_event(UserEvent::Resize(ResizeDirection::NorthEast))
                }
                "resize:NorthWest" => {
                    proxy.send_event(UserEvent::Resize(ResizeDirection::NorthWest))
                }
                "resize:SouthEast" => {
                    proxy.send_event(UserEvent::Resize(ResizeDirection::SouthEast))
                }
                "resize:SouthWest" => {
                    proxy.send_event(UserEvent::Resize(ResizeDirection::SouthWest))
                }
                _ => Ok(()),
            };
        })
        .build(&window)
        .context("cannot create the WebView2 window")?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            }
            | Event::UserEvent(UserEvent::Close) => *control_flow = ControlFlow::Exit,
            Event::UserEvent(UserEvent::Minimize) => window.set_minimized(true),
            Event::UserEvent(UserEvent::Maximize) => window.set_maximized(!window.is_maximized()),
            Event::UserEvent(UserEvent::Drag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(UserEvent::Resize(direction)) => {
                let _ = window.drag_resize_window(direction);
            }
            _ => {}
        }
    });
}
