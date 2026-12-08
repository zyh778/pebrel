//! Owns the fitted Gaussian-blurred wallpaper strips for left and right sidebars.

use super::{optics, *};
use gpui::Context;
use std::time::Duration;

#[derive(Clone, Default)]
pub(in crate::gpui_shell) struct SidebarStrips {
    pub(super) left: Option<(Pixels, Arc<RenderImage>)>,
    pub(super) right: Option<(Pixels, Arc<RenderImage>)>,
}

#[derive(Clone, PartialEq)]
struct Request {
    source: Arc<RenderImage>,
    geometry: optics::StripGeometry,
    appearance: optics::StripAppearance,
}

#[derive(Default)]
struct StripSlot {
    request: Option<Request>,
    image: Option<Arc<RenderImage>>,
    generation: Arc<AtomicU64>,
    loading: bool,
}

impl StripSlot {
    fn retire(&mut self, cx: &mut App) {
        if let Some(image) = self.image.take() {
            retire_images([image], cx);
        }
    }

    fn current(&self) -> Option<(Pixels, Arc<RenderImage>)> {
        self.image
            .as_ref()
            .zip(self.request.as_ref())
            .map(|(image, request)| (px(request.geometry.width), image.clone()))
    }
}

#[derive(Default)]
pub(in crate::gpui_shell) struct WorkspaceStrip {
    left: StripSlot,
    right: StripSlot,
}

impl WorkspaceStrip {
    pub(in crate::gpui_shell) fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|strip, cx| {
            strip.left.generation.fetch_add(1, Ordering::Release);
            strip.right.generation.fetch_add(1, Ordering::Release);
            strip.left.retire(cx);
            strip.right.retire(cx);
        })
        .detach();
        Self::default()
    }

    pub(in crate::gpui_shell) fn configure(
        &mut self,
        left_sidebar: Option<f32>,
        right_sidebar: Option<f32>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> SidebarStrips {
        let left_req = left_sidebar.and_then(|width| Request::for_window(width, false, window, cx));
        if self.left.request != left_req {
            self.left.request = left_req;
            self.left.generation.fetch_add(1, Ordering::Release);
            self.left.retire(cx);
            self.start_slot(false, cx);
        }
        let right_req =
            right_sidebar.and_then(|width| Request::for_window(width, true, window, cx));
        if self.right.request != right_req {
            self.right.request = right_req;
            self.right.generation.fetch_add(1, Ordering::Release);
            self.right.retire(cx);
            self.start_slot(true, cx);
        }
        SidebarStrips { left: self.left.current(), right: self.right.current() }
    }

    fn start_slot(&mut self, is_right: bool, cx: &mut Context<Self>) {
        let slot = if is_right { &mut self.right } else { &mut self.left };
        if slot.loading {
            return;
        }
        let Some(request) = slot.request.clone() else { return };
        slot.loading = true;
        let generation = slot.generation.clone();
        let version = generation.load(Ordering::Acquire);
        let settle = cx.background_executor().timer(Duration::from_millis(90));
        let task = cx.background_executor().spawn(async move {
            settle.await;
            let cancelled = || generation.load(Ordering::Acquire) != version;
            let dimensions = request.source.size(0);
            image_loader::prepare_strip(
                request.source.as_bytes(0)?,
                (dimensions.width.0 as u32, dimensions.height.0 as u32),
                request.geometry,
                request.appearance,
                cancelled,
            )
        });
        cx.spawn(async move |this, cx| {
            let image = task.await;
            let _ = this.update(cx, |strip, cx| {
                let slot = if is_right { &mut strip.right } else { &mut strip.left };
                slot.loading = false;
                if slot.generation.load(Ordering::Acquire) != version {
                    strip.start_slot(is_right, cx);
                } else if let Some(pixels) = image {
                    slot.image = Some(Arc::new(RenderImage::new([Frame::new(pixels)])));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Request {
    fn for_window(sidebar: f32, right_edge: bool, window: &Window, cx: &App) -> Option<Self> {
        let skin = crate::gpui_shell::theme::resolved_skin(cx);
        let effects = cx.try_global::<VisualEffects>()?;
        let layout = effects.layout;
        let wallpaper = effects.wallpaper.as_ref()?;
        if effects.kind.is_animated()
            || !layout.cover_chrome
            || layout.opacity <= 0.0
            || layout.sidebar_blur <= 0.0
        {
            return None;
        }
        let source = wallpaper.images.as_ref()?.sharp.clone();
        let viewport = window.viewport_size();
        let scale = window.scale_factor().max(0.5);
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        if width <= 0.0 || height <= 0.0 || sidebar <= 0.0 {
            return None;
        }
        let anchor = Bounds::new(point(px(0.0), px(0.0)), viewport);
        let rect = image_bounds(wallpaper, layout, anchor, scale);
        if rect.size.width <= px(0.0) || rect.size.height <= px(0.0) {
            return None;
        }
        let bg = skin.panel;
        let tint = [bg.b, bg.g, bg.r];
        let tint = if skin.is_light {
            tint
        } else {
            tint.map(|channel| (f32::from(channel) * 0.65).round() as u8)
        };
        Some(Self {
            source,
            geometry: optics::StripGeometry {
                sidebar,
                width: (sidebar + optics::FEATHER).min(width),
                height,
                viewport_width: width,
                scale,
                right_edge,
                image: [
                    rect.origin.x.into(),
                    rect.origin.y.into(),
                    rect.size.width.into(),
                    rect.size.height.into(),
                ],
            },
            appearance: optics::StripAppearance {
                tint,
                is_light: skin.is_light,
                blur_strength: layout.sidebar_blur,
            },
        })
    }
}
