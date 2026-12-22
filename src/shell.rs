use crate::{
    app::App,
    canvas::{Canvas, Frame, Lost, Rendering},
    desktop::Windows,
    window_frame,
};
use egui::{
    Context, FullOutput, ImageData, LogicOutput, RawInput, TextureId, TextureOptions,
    TexturesDelta, ViewportBuilder, ViewportEvent, ViewportId, ViewportInfo, epaint::ImageDelta,
};
use egui_winit::accesskit_winit;
use rust_i18n::t;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

const HIDDEN_INTERVAL: Duration = Duration::from_millis(100);

type Create = Box<dyn FnOnce(&Context, isize) -> App<Windows>>;

enum Message {
    Repaint { when: Instant, pass: u64 },
    Accessibility(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for Message {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Accessibility(event)
    }
}

struct Shell {
    context: Context,
    proxy: EventLoopProxy<Message>,
    builder: ViewportBuilder,
    create: Option<Create>,
    running: Option<Running>,
    next: Option<Instant>,
    error: Option<String>,
}

struct Running {
    window: Window,
    handle: isize,
    input: egui_winit::State,
    info: ViewportInfo,
    unread: RawInput,
    textures: TexturesDelta,
    app: App<Windows>,
    canvas: Canvas,
    rendering: Rendering,
    is_shown: bool,
}

pub fn run(
    builder: ViewportBuilder,
    create: impl FnOnce(&Context, isize) -> App<Windows> + 'static,
) -> Result<(), String> {
    let event_loop = EventLoop::with_user_event()
        .build()
        .map_err(|error| error.to_string())?;
    let context = Context::default();
    let proxy = event_loop.create_proxy();
    let repaint = proxy.clone();
    context.set_request_repaint_callback(move |request| {
        let _ = repaint.send_event(Message::Repaint {
            when: Instant::now() + request.delay,
            pass: request.current_cumulative_pass_nr,
        });
    });
    context.add_font_provider(Arc::new(
        egui_system_font_provider::SystemFontProvider::new(),
    ));
    let mut shell = Shell {
        context,
        proxy,
        builder,
        create: Some(Box::new(create)),
        running: None,
        next: None,
        error: None,
    };
    event_loop
        .run_app(&mut shell)
        .map_err(|error| error.to_string())?;
    shell.error.map_or(Ok(()), Err)
}

impl Shell {
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let Some(create) = self.create.take() else {
            return Ok(());
        };
        let builder = self.builder.clone().with_visible(false);
        let window = egui_winit::create_window(&self.context, event_loop, &builder)
            .map_err(|error| error.to_string())?;
        let handle = window_frame::install(&window);
        window_frame::center(handle);
        let mut app = create(&self.context, handle);
        let rendering = app.rendering();
        let canvas = Canvas::new(rendering);
        app.start_canvas(canvas.name());
        let mut input = egui_winit::State::new(
            self.context.clone(),
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            event_loop.system_theme(),
            Some(canvas.max_side()),
        );
        input.init_accesskit(event_loop, &window, self.proxy.clone());
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.context, &window, true);
        self.running = Some(Running {
            window,
            handle,
            input,
            info,
            unread: RawInput::default(),
            textures: TexturesDelta::default(),
            app,
            canvas,
            rendering,
            is_shown: false,
        });
        self.paint(event_loop);
        Ok(())
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = &mut self.running else {
            return;
        };
        self.next = None;
        match running.update(&self.context, event_loop) {
            Ok(true) => {}
            Ok(false) => event_loop.exit(),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn paint_if_due(&mut self, event_loop: &ActiveEventLoop) {
        if self.next.is_some_and(|next| next <= Instant::now())
            && let Some(running) = &self.running
        {
            if running.window.is_minimized() == Some(true) {
                self.paint(event_loop);
            } else {
                self.next = None;
                running.window.request_redraw();
            }
        }
    }

    fn schedule(&mut self, when: Instant) {
        self.next = Some(self.next.map_or(when, |next| next.min(when)));
    }
}

impl ApplicationHandler<Message> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.start(event_loop) {
            self.error = Some(format!("{}\n\n{error}", t!("error.open_window")));
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        let Some(running) = &mut self.running else {
            return;
        };
        match message {
            Message::Repaint { when, pass } => {
                let current = self.context.cumulative_pass_nr();
                if current == pass || current == pass + 1 {
                    let hidden = running.window.is_minimized() == Some(true);
                    let earliest = Instant::now() + HIDDEN_INTERVAL;
                    self.schedule(if hidden { when.max(earliest) } else { when });
                }
            }
            Message::Accessibility(event) => {
                match event.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => {
                        self.context.enable_accesskit();
                    }
                    accesskit_winit::WindowEvent::ActionRequested(request) => {
                        running.input.on_accesskit_action_request(request);
                    }
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                        self.context.disable_accesskit();
                    }
                }
                self.schedule(Instant::now());
            }
        }
        self.paint_if_due(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(running) = &mut self.running else {
            return;
        };
        if event == WindowEvent::CloseRequested {
            running.info.events.push(ViewportEvent::Close);
            self.paint(event_loop);
            return;
        }
        if event == WindowEvent::RedrawRequested {
            self.paint(event_loop);
            return;
        }
        let response = running.input.on_window_event(&running.window, &event);
        match event {
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                self.paint(event_loop);
            }
            WindowEvent::Occluded(occluded) => running.info.occluded = Some(occluded),
            _ if response.repaint => self.schedule(Instant::now()),
            _ => {}
        }
        self.paint_if_due(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.paint_if_due(event_loop);
        event_loop.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.running = None;
    }
}

impl Running {
    fn update(&mut self, context: &Context, event_loop: &ActiveEventLoop) -> Result<bool, String> {
        egui_winit::update_viewport_info(&mut self.info, context, &self.window, false);
        let mut raw = std::mem::take(&mut self.unread);
        raw.append(self.input.take_egui_input(&self.window));
        raw.viewports.insert(ViewportId::ROOT, self.info.clone());
        let is_closing = self.info.close_requested();
        self.info.events.clear();

        let is_visible = !self.is_shown || self.info.visible().unwrap_or(true);
        let app = &mut self.app;
        if !is_visible {
            let LogicOutput {
                platform_output,
                viewport_commands,
            } = context.run_logic(&raw, |context| app.advance(context));
            self.unread = raw;
            self.unread.viewports.clear();
            self.input.handle_platform_output_with_event_loop(
                &self.window,
                event_loop,
                platform_output,
            );
            self.obey(context, viewport_commands.into_values().flatten());
            return Ok(!is_closing);
        }

        let FullOutput {
            platform_output,
            textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = context.run_ui(raw, |ui| {
            app.advance(ui.ctx());
            app.show(ui);
        });
        self.textures.append(textures_delta);
        self.input.handle_platform_output_with_event_loop(
            &self.window,
            event_loop,
            platform_output,
        );
        let commands = viewport_output.into_values().flat_map(|view| view.commands);
        if is_closing {
            self.textures.clear();
            return Ok(false);
        }

        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            self.obey(context, commands);
            return Ok(true);
        }
        let primitives = context.tessellate(shapes, pixels_per_point);
        let frame = Frame {
            size: size.into(),
            pixels_per_point,
            primitives: &primitives,
            textures: &self.textures,
        };
        if !self.is_shown {
            window_frame::cloak(self.handle, true);
            self.window.set_visible(true);
        }
        let handle = self.handle;
        let painted = self.canvas.paint(&frame, |pixels, stride| {
            window_frame::show_pixels(handle, pixels, stride, size.into());
        });
        match painted {
            Ok(()) => {
                self.textures.clear();
                if !std::mem::replace(&mut self.is_shown, true) {
                    window_frame::cloak(self.handle, false);
                }
                if self.app.rendering() != self.rendering {
                    self.rendering = self.app.rendering();
                    self.replace_canvas(context, self.rendering);
                }
            }
            Err(Lost) => self.replace_canvas(context, Rendering::Cpu),
        }
        if context.has_requested_repaint() {
            window_frame::wait_for_display();
        }
        self.obey(context, commands);
        Ok(true)
    }

    fn obey(
        &mut self,
        context: &Context,
        commands: impl IntoIterator<Item = egui::ViewportCommand>,
    ) {
        let mut unused = Vec::new();
        egui_winit::process_viewport_commands(
            context,
            &mut self.info,
            commands,
            &self.window,
            &mut unused,
        );
    }

    fn replace_canvas(&mut self, context: &Context, rendering: Rendering) {
        self.canvas = Canvas::new(rendering);
        self.input.set_max_texture_side(self.canvas.max_side());
        self.app.start_canvas(self.canvas.name());
        self.textures.clear();
        let letters = ImageData::Color(Arc::new(context.fonts(|fonts| fonts.image())));
        let letters = ImageDelta::full(letters, TextureOptions::LINEAR);
        self.textures
            .set
            .insert(TextureId::default(), vec![letters].into());
        context.request_repaint();
    }
}
