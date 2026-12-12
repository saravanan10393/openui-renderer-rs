//! Drawing a layer: its own SVG elements, then the wrapper with transform, opacity,
//! filter, clip and mask.
use super::{Kind, Layer, Rect4};
use crate::canvas::color::{parse_color, rgb};
use crate::canvas::context::Cx;
use crate::canvas::fx::State;
use crate::canvas::motion::Val;
use crate::canvas::paint::{Paint, Stroke};
use crate::canvas::shader::{ShaderInput, Uniform};
use crate::canvas::svg::{at, el, text_node};
use crate::canvas::text::{Fit, grouped};
use crate::canvas::{DEFAULT_FONT, Node, h, w};
use fframes::three_d::Texture;
use fframes::usvgr::svgtree::{Attribute, NestedSvgDocument, SvgAttributeValue};
use fframes::{BreakLinesOpts, Clip, FontQuery, ShaderUniforms, Svgr};

impl Layer {
    /// Fill and stroke attributes of a shape.
    fn paint_attrs<'a>(&self, cx: &mut Cx<'_, 'a, '_>, stroke_only: bool) -> Vec<Option<Attribute<'a>>> {
        let mut attrs = vec![];
        let fill = match (&self.fill, &self.stroke) {
            _ if stroke_only => "none".to_owned(),
            (Some(paint), _) => paint.reference(cx),
            (None, Some(_)) => "none".to_owned(),
            (None, None) => "#ffffff".to_owned(),
        };
        attrs.push(at("fill", fill));
        let default_line = Stroke { paint: Paint::Color("#ffffff".into()), width: 4.0, dash: None, cap: None };
        let stroke = self.stroke.as_ref().or(stroke_only.then_some(&default_line));
        if let Some(stroke) = stroke {
            attrs.push(at("stroke", stroke.paint.reference(cx)));
            attrs.push(at("stroke-width", stroke.width));
            attrs.push(stroke.dash.clone().and_then(|dash| at("stroke-dasharray", dash)));
            attrs.push(stroke.cap.clone().and_then(|cap| at("stroke-linecap", cap)));
        }
        attrs
    }

    /// The layer's own elements, before its wrapper (transform, opacity, filter, clip).
    fn elements<'a>(&'a self, cx: &mut Cx<'_, 'a, '_>, state: &State<'_>) -> Vec<Node<'a>> {
        let shape = |tag: &str, mut attrs: Vec<Option<Attribute<'a>>>, paint: Vec<Option<Attribute<'a>>>| {
            attrs.extend(paint);
            vec![el(tag, attrs, vec![])]
        };
        let mut nodes = match &self.kind {
            Kind::Image { file, area, fit } => {
                if cx.ctx.get_image(file).is_none() {
                    return missing(area, if file.is_empty() { "picture not generated" } else { file });
                }
                let mut attrs = area.attrs();
                match (state.effect, cx.ctx.get_image(file)) {
                    // An effect redraws the picture with a shader, scaled to cover the layer.
                    (Some(effect), Some(picture)) => {
                        attrs.push(at("href", effect.draw(cx, picture).href()));
                        attrs.push(at("preserveAspectRatio", "none"));
                    }
                    _ => {
                        attrs.push(at("href", file.clone()));
                        attrs.push(at("preserveAspectRatio", *fit));
                    }
                }
                vec![el("image", attrs, vec![])]
            }
            Kind::VideoClip { clip, area, fit } => match clip.image(cx) {
                Some(image) => {
                    let mut attrs = area.attrs();
                    match state.effect {
                        // An effect redraws each frame of the clip with a shader.
                        Some(effect) => {
                            attrs.push(at("href", effect.draw(cx, &image).href()));
                            attrs.push(at("preserveAspectRatio", "none"));
                        }
                        None => {
                            attrs.push(at("href", image.href()));
                            attrs.push(at("preserveAspectRatio", *fit));
                        }
                    }
                    vec![el("image", attrs, vec![])]
                }
                None if cx.ctx.get_video(&clip.file).is_none() => return missing(area, &clip.file),
                None => vec![],
            },
            Kind::Backdrop { shader, area, params, tint } => {
                // The fade is done by the shader: a see-through group would have nothing beneath it to read.
                let uniforms = ShaderUniforms::new().float4("uGlass", params[0], params[1], params[2], state.opacity * cx.arrival).float4("uTint", tint[0], tint[1], tint[2], tint[3]);
                let mut attrs = area.attrs();
                attrs.push(at("href", shader.0.draw(cx.frame, uniforms).href()));
                attrs.push(at("preserveAspectRatio", "none"));
                vec![el("image", attrs, vec![])]
            }
            Kind::Lottie { file, area, start, speed, repeat } => {
                let mut options = fframes::LottieOptions { start: *start, speed: *speed, looping: *repeat, ..Default::default() };
                if let Some(area) = area {
                    (options.x, options.y, options.width, options.height) = (area.x, area.y, Some(area.w), Some(area.h));
                }
                cx.frame.play_lottie(cx.ctx, file, options).svg_tree.nodes
            }
            Kind::Scene3D { scene, area } => {
                let textures: Vec<_> = scene.surfaces().iter().enumerate().map(|(index, surface)| surface_texture(cx, scene, index, surface)).collect();
                let mut attrs = area.attrs();
                attrs.push(at("href", scene.draw(cx.t, cx.total, cx.frame.fps.max(1) as f32, &textures).href()));
                attrs.push(at("preserveAspectRatio", "none"));
                vec![el("image", attrs, vec![])]
            }
            Kind::Gpu { shader, area } => match shader.draw((area.w * crate::three::draft_scale()).round() as u32, (area.h * crate::three::draft_scale()).round() as u32, cx.t, cx.levels.voice, cx.levels.music) {
                Some(image) => {
                    let mut attrs = area.attrs();
                    attrs.push(at("href", image.href()));
                    attrs.push(at("preserveAspectRatio", "none"));
                    vec![el("image", attrs, vec![])]
                }
                None => vec![],
            },
            Kind::Spectrum { area, bars, gap, radius, source, mirror } => {
                let paint = self.paint_attrs(cx, false);
                let heights = cx.spectrum(*source, *bars);
                let step = area.w / *bars as f32;
                heights
                    .into_iter()
                    .enumerate()
                    .map(|(i, level)| {
                        let high = (area.h * level).max(2.0);
                        let y = if *mirror { area.y + (area.h - high) / 2.0 } else { area.y + area.h - high };
                        let mut attrs = vec![at("x", area.x + step * i as f32 + step * gap / 2.0), at("y", y), at("width", step * (1.0 - gap)), at("height", high), at("rx", *radius)];
                        attrs.extend(paint.clone());
                        el("rect", attrs, vec![])
                    })
                    .collect()
            }
            Kind::Shader { shader, area, uniforms, image } => {
                let mut values = ShaderUniforms::new();
                for (name, uniform) in uniforms {
                    values = match *uniform {
                        Uniform::Float(a) => values.float(name.clone(), a),
                        Uniform::Float2(a, b) => values.float2(name.clone(), a, b),
                        Uniform::Float3(a, b, c) => values.float3(name.clone(), a, b, c),
                        Uniform::Float4(a, b, c, d) => values.float4(name.clone(), a, b, c, d),
                        Uniform::Int(a) => values.int(name.clone(), a),
                    };
                }
                // How loud the sound is, for shaders that declare these.
                values = values.float("iVoice", cx.levels.voice).float("iMusic", cx.levels.music);
                match image {
                    Some(ShaderInput::Image(file)) => {
                        if let Some(picture) = cx.ctx.get_image(file) {
                            values = values.float2("iChannelSize", picture.metadata.width as f32, picture.metadata.height as f32).image("iChannel0", picture);
                        }
                    }
                    Some(ShaderInput::Clip(clip)) => {
                        if let Some(picture) = clip.image(cx) {
                            values = values.float2("iChannelSize", picture.metadata.width as f32, picture.metadata.height as f32).image("iChannel0", &picture);
                        }
                    }
                    None => {}
                }
                let image = shader.0.draw(cx.frame, values);
                let mut attrs = area.attrs();
                attrs.push(at("href", image.href()));
                attrs.push(at("preserveAspectRatio", "none"));
                vec![el("image", attrs, vec![])]
            }
            Kind::Rect { area, radius } => {
                let mut attrs = area.attrs();
                if *radius > 0.0 {
                    attrs.push(at("rx", *radius));
                }
                let paint = self.paint_attrs(cx, false);
                shape("rect", attrs, paint)
            }
            Kind::Circle { cx: x, cy: y, r } => {
                let paint = self.paint_attrs(cx, false);
                shape("circle", vec![at("cx", *x), at("cy", *y), at("r", *r)], paint)
            }
            Kind::Ellipse { cx: x, cy: y, rx, ry } => {
                let paint = self.paint_attrs(cx, false);
                shape("ellipse", vec![at("cx", *x), at("cy", *y), at("rx", *rx), at("ry", *ry)], paint)
            }
            Kind::Line { x1, y1, x2, y2 } => {
                let paint = self.paint_attrs(cx, true);
                shape("line", vec![at("x1", *x1), at("y1", *y1), at("x2", *x2), at("y2", *y2)], paint)
            }
            Kind::Path { d } => {
                let paint = self.paint_attrs(cx, false);
                shape("path", vec![at("d", d.clone())], paint)
            }
            Kind::Text { text, style, max_width, line_height, max_height, fit, fitted } => {
                // The font is asked for by the layer's own family name, at whatever size is tried.
                let font = |size: f32| FontQuery { size: size as usize, ..style.query() };
                let wrap = |cx: &mut Cx<'_, 'a, '_>, size: f32| -> Vec<String> {
                    match max_width {
                        Some(width) => {
                            let opts = BreakLinesOpts::<usize, usize> { font: font(size), width: *width as usize, ..Default::default() };
                            match cx.frame.text_break_lines_structure(cx.ctx, text, opts) {
                                Some(structure) if !structure.lines.is_empty() => structure.lines.into_iter().map(|line| line.words.join(" ")).collect(),
                                _ => vec![text.clone()],
                            }
                        }
                        None => text.lines().map(str::to_owned).collect(),
                    }
                };
                // Too big for its box: the size comes down, by up to two thirds, until the
                // lines fit the height (or the one line the width). Worked out once.
                let asked = style.size;
                let mut style = style.clone();
                if let (Fit::Shrink, Some(_)) = (*fit, max_width) {
                    style.size = *fitted.get_or_init(|| {
                        let mut size = asked;
                        while size > asked * 0.34 {
                            let lines = wrap(cx, size).len() as f32;
                            if max_height.map_or(lines <= 1.0, |height| (lines - 1.0) * size * line_height + size <= height) {
                                break;
                            }
                            size *= 0.94;
                        }
                        size
                    });
                }
                let lines: Vec<String> = match (*fit, max_width) {
                    // One line, cut short with an ellipsis.
                    (Fit::Ellipsis, Some(width)) => {
                        let cut = cx.frame.text_fit(cx.ctx, font(asked), text, *width as usize, fframes::TextOverflow::Ellipsis);
                        vec![cut.map_or_else(|| text.clone(), std::borrow::Cow::into_owned)]
                    }
                    _ => wrap(cx, style.size),
                };
                let fill = style.paint.reference(cx);
                let total: usize = lines.iter().map(|line| line.chars().count()).sum();
                let mut budget = (state.reveal * total as f32).ceil() as usize;
                let mut nodes = vec![];
                for (i, line) in lines.into_iter().enumerate() {
                    let shown: String = line.chars().take(budget).collect();
                    budget = budget.saturating_sub(line.chars().count());
                    if !shown.is_empty() {
                        nodes.push(style.line(cx, &fill, style.y + style.size * line_height * i as f32, shown));
                    }
                }
                nodes
            }
            Kind::Counter { from, to, tween, decimals, prefix, suffix, style } => {
                let value = from + (to - from) * tween.progress(cx.t).clamp(0.0, 1.0);
                let fill = style.paint.reference(cx);
                vec![style.line(cx, &fill, style.y, format!("{prefix}{}{suffix}", grouped(value, *decimals)))]
            }
            Kind::Group { layers } => layers.iter().map(|layer| layer.render(cx)).collect(),
            Kind::Svg { nodes } => nodes.clone(),
        };
        // Animated or set attributes go onto the layer's own element.
        if !state.attrs.is_empty() && !matches!(self.kind, Kind::Group { .. } | Kind::Svg { .. } | Kind::Spectrum { .. } | Kind::Lottie { .. }) {
            for node in nodes.iter_mut().flatten() {
                let mut attrs = std::mem::take(&mut node.attrs).into_vec();
                for (id, value) in &state.attrs {
                    attrs.retain(|attr| attr.name != *id);
                    let value: SvgAttributeValue<'a> = match value {
                        Val::Num(n) => (*n).into(),
                        Val::Color(c) => format!("rgba({},{},{},{})", c[0].round(), c[1].round(), c[2].round(), c[3].clamp(0.0, 1.0)).into(),
                        Val::Text(text) => text.clone().into(),
                    };
                    attrs.push(Attribute { name: *id, value });
                }
                node.attrs = attrs.into_boxed_slice();
            }
        }
        nodes
    }

    pub fn render<'a>(&'a self, cx: &mut Cx<'_, 'a, '_>) -> Node<'a> {
        let state = State::at(&self.fx, cx.t, cx.total, cx.levels);
        if !state.visible || state.opacity <= 0.001 {
            return None;
        }
        let children = self.elements(cx, &state);
        let mut attrs = vec![];
        if let Some(transform) = state.transform(self.origin()) {
            attrs.push(at("transform", transform));
        }
        if state.opacity < 0.999 && !matches!(self.kind, Kind::Backdrop { .. }) {
            attrs.push(at("opacity", state.opacity));
        }
        if let Some(filter) = filter(cx, &state) {
            attrs.push(at("filter", filter));
        }
        if let Some(shape) = state.clip {
            let id = cx.id();
            let shape_state = State::at(&shape.fx, cx.t, cx.total, cx.levels);
            let mut shapes = shape.elements(cx, &shape_state);
            if let Some(transform) = shape_state.transform(shape.origin()) {
                for node in shapes.iter_mut().flatten() {
                    let mut own = std::mem::take(&mut node.attrs).into_vec();
                    own.extend(at("transform", transform.clone()));
                    node.attrs = own.into_boxed_slice();
                }
            }
            cx.defs.push(el("clipPath", vec![at("id", id.clone())], shapes));
            attrs.push(at("clip-path", format!("url(#{id})")));
        }
        if let Some(layer) = state.mask {
            let id = cx.id();
            let content = layer.render(cx);
            cx.defs.push(el(
                "mask",
                vec![at("id", id.clone()), at("maskUnits", "userSpaceOnUse"), at("x", -w()), at("y", -h()), at("width", w() * 3.0), at("height", h() * 3.0)],
                vec![content],
            ));
            attrs.push(at("mask", format!("url(#{id})")));
        }
        if let Some(mode) = state.blend {
            attrs.push(at("style", format!("mix-blend-mode:{mode}")));
        }
        el("g", attrs, children)
    }
}

/// What is painted on a 3D object, as a texture for this frame.
fn surface_texture<'a>(cx: &mut Cx<'_, 'a, '_>, scene: &'a crate::three::Scene3D, index: usize, surface: &'a crate::three::Surface) -> Option<std::sync::Arc<Texture>> {
    use crate::three::Surface;
    match surface {
        Surface::Image(file) => scene.keep(index, || Some(std::sync::Arc::new(Texture::from_image(cx.ctx.get_image(file)?)))),
        Surface::Clip { file, from, speed, looping } => {
            let mut clip = Clip::new(file.as_str(), *from..).speed(*speed);
            if *looping {
                clip = clip.looping();
            }
            Some(std::sync::Arc::new(Texture::from_image(&clip.image_at_width(cx.frame, cx.ctx, 1024)?)))
        }
        // Drawn on a canvas of the video's size, like a screen inside the scene.
        Surface::Layers(layers) => {
            let outer = std::mem::take(&mut cx.defs);
            let content: Vec<Node<'a>> = layers.iter().map(|layer| layer.render(cx)).collect();
            let defs = std::mem::replace(&mut cx.defs, outer);
            let mut nodes = vec![el("defs", vec![], defs)];
            nodes.extend(content);
            let root = el("svg", vec![at("viewBox", format!("0 0 {} {}", w(), h())), at("width", w()), at("height", h())], nodes);
            let image = cx.ctx.render_svgr(Svgr { svg_tree: NestedSvgDocument::from_nodes(vec![root]) }, 1024, (1024.0 * h() / w()).round() as u32)?;
            Some(std::sync::Arc::new(Texture::from_image(&image)))
        }
    }
}

/// Shown in place of a picture or clip whose file is not in the media folder.
fn missing<'a>(area: &Rect4, label: &str) -> Vec<Node<'a>> {
    let mut attrs = area.attrs();
    attrs.push(at("fill", "#1f2937"));
    let (cx, cy) = area.center();
    vec![
        el("rect", attrs, vec![]),
        el(
            "text",
            vec![at("x", cx.to_string()), at("y", cy.to_string()), at("text-anchor", "middle"), at("font-family", DEFAULT_FONT), at("font-size", 36.0), at("fill", "#9ca3af")],
            vec![text_node(format!("missing: {}", label.chars().take(60).collect::<String>()))],
        ),
    ]
}

/// One `<filter>` for a layer's blur, colour grade and shadow, or nothing.
fn filter<'a>(cx: &mut Cx<'_, 'a, '_>, state: &State<'_>) -> Option<String> {
    let mut steps = vec![];
    if state.blur > 0.05 {
        steps.push(el("feGaussianBlur", vec![at("stdDeviation", state.blur)], vec![]));
    }
    if let Some((brightness, contrast, saturation)) = state.grade {
        if (saturation - 1.0).abs() > 0.001 {
            steps.push(el("feColorMatrix", vec![at("type", "saturate"), at("values", saturation.max(0.0))], vec![]));
        }
        if (brightness - 1.0).abs() > 0.001 || (contrast - 1.0).abs() > 0.001 {
            // out = contrast * (in * brightness - 0.5) + 0.5
            let slope = contrast * brightness;
            let intercept = 0.5 - 0.5 * contrast;
            let channel = |tag: &str| el(tag, vec![at("type", "linear"), at("slope", slope), at("intercept", intercept)], vec![]);
            steps.push(el("feComponentTransfer", vec![], vec![channel("feFuncR"), channel("feFuncG"), channel("feFuncB")]));
        }
    }
    if let Some(shadow) = state.shadow {
        let mut attrs = vec![at("dx", shadow.dx), at("dy", shadow.dy), at("stdDeviation", shadow.blur / 2.0)];
        match parse_color(&shadow.color) {
            Some(color) => {
                attrs.push(at("flood-color", rgb(color)));
                attrs.push(at("flood-opacity", color[3].clamp(0.0, 1.0)));
            }
            None => attrs.push(at("flood-color", shadow.color.clone())),
        }
        steps.push(el("feDropShadow", attrs, vec![]));
    }
    if steps.is_empty() {
        return None;
    }
    let id = cx.id();
    cx.defs.push(el(
        "filter",
        vec![at("id", id.clone()), at("x", "-25%"), at("y", "-25%"), at("width", "150%"), at("height", "150%"), at("color-interpolation-filters", "sRGB")],
        steps,
    ));
    Some(format!("url(#{id})"))
}
