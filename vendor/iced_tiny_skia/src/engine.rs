use crate::Primitive;
use crate::core::renderer::Quad;
use crate::core::{
    Background, Color, Gradient, Rectangle, Transformation, Vector, border,
};
use crate::graphics::{Image, Mesh, Text};
use crate::text;

#[derive(Debug)]
pub struct Engine {
    text_pipeline: text::Pipeline,
    pub(crate) raster_pipeline: crate::raster::Pipeline,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            text_pipeline: text::Pipeline::new(),
            raster_pipeline: crate::raster::Pipeline::new(),
        }
    }

    pub fn draw_quad(
        &mut self,
        quad: &Quad,
        background: &Background,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: &mut tiny_skia::Mask,
        clip_bounds: Rectangle,
    ) {
        let physical_bounds = quad.bounds * transformation;

        if !clip_bounds.intersects(&physical_bounds) {
            return;
        }

        let layer_mask = &*clip_mask;
        let clip_mask =
            (!physical_bounds.is_within(&clip_bounds)).then_some(layer_mask);

        let transform = into_transform(transformation);

        // Make sure the border radius is not larger than the bounds
        let border_width = quad
            .border
            .width
            .min(quad.bounds.width / 2.0)
            .min(quad.bounds.height / 2.0);

        let mut fill_border_radius = <[f32; 4]>::from(quad.border.radius);

        for radius in &mut fill_border_radius {
            *radius = (*radius)
                .min(quad.bounds.width / 2.0)
                .min(quad.bounds.height / 2.0);
        }

        let path = rounded_rectangle(quad.bounds, fill_border_radius);

        let shadow = quad.shadow;

        if shadow.color.a > 0.0 {
            let shadow_bounds = Rectangle {
                x: quad.bounds.x + shadow.offset.x - shadow.blur_radius,
                y: quad.bounds.y + shadow.offset.y - shadow.blur_radius,
                width: quad.bounds.width + shadow.blur_radius * 2.0,
                height: quad.bounds.height + shadow.blur_radius * 2.0,
            } * transformation;

            let radii = fill_border_radius
                .into_iter()
                .map(|radius| radius * transformation.scale_factor())
                .collect::<Vec<_>>();
            let half_width = physical_bounds.width / 2.0;
            let half_height = physical_bounds.height / 2.0;

            // No more of it than shows.
            let seen = shadow_bounds
                .intersection(&clip_bounds)
                .unwrap_or(Rectangle::with_size(crate::core::Size::ZERO));
            let left = (shadow_bounds.x as u32).max(seen.x as u32);
            let top = (shadow_bounds.y as u32).max(seen.y as u32);
            let right = (shadow_bounds.x as u32 + shadow_bounds.width as u32)
                .min((seen.x + seen.width).ceil() as u32);
            let bottom = (shadow_bounds.y as u32 + shadow_bounds.height as u32)
                .min((seen.y + seen.height).ceil() as u32);

            let colors = (top..bottom)
                .flat_map(|y| (left..right).map(move |x| (x as f32, y as f32)))
                .filter_map(|(x, y)| {
                    tiny_skia::Size::from_wh(half_width, half_height).map(
                        |size| {
                            let shadow_distance = rounded_box_sdf(
                                Vector::new(
                                    x - physical_bounds.position().x
                                        - (shadow.offset.x
                                            * transformation.scale_factor())
                                        - half_width,
                                    y - physical_bounds.position().y
                                        - (shadow.offset.y
                                            * transformation.scale_factor())
                                        - half_height,
                                ),
                                size,
                                &radii,
                            )
                            .max(0.0);
                            let shadow_alpha = 1.0
                                - smoothstep(
                                    -shadow.blur_radius
                                        * transformation.scale_factor(),
                                    shadow.blur_radius
                                        * transformation.scale_factor(),
                                    shadow_distance,
                                );

                            let mut color = into_color(shadow.color);
                            color.apply_opacity(shadow_alpha);

                            color.to_color_u8().premultiply()
                        },
                    )
                })
                .collect();

            if let Some(pixmap) = tiny_skia::IntSize::from_wh(
                right.saturating_sub(left),
                bottom.saturating_sub(top),
            )
            .and_then(|size| {
                tiny_skia::Pixmap::from_vec(bytemuck::cast_vec(colors), size)
            }) {
                pixels.draw_pixmap(
                    left as i32,
                    top as i32,
                    pixmap.as_ref(),
                    &tiny_skia::PixmapPaint::default(),
                    tiny_skia::Transform::default(),
                    (!shadow_bounds.is_within(&clip_bounds))
                        .then_some(layer_mask),
                );
            }
        }

        pixels.fill_path(
            &path,
            &tiny_skia::Paint {
                shader: match background {
                    Background::Color(color) => {
                        tiny_skia::Shader::SolidColor(into_color(*color))
                    }
                    Background::Gradient(Gradient::Linear(linear)) => {
                        let (start, end) =
                            linear.angle.to_distance(&quad.bounds);

                        let stops: Vec<tiny_skia::GradientStop> = linear
                            .stops
                            .into_iter()
                            .flatten()
                            .map(|stop| {
                                tiny_skia::GradientStop::new(
                                    stop.offset,
                                    tiny_skia::Color::from_rgba(
                                        stop.color.b,
                                        stop.color.g,
                                        stop.color.r,
                                        stop.color.a,
                                    )
                                    .expect("Create color"),
                                )
                            })
                            .collect();

                        tiny_skia::LinearGradient::new(
                            tiny_skia::Point {
                                x: start.x,
                                y: start.y,
                            },
                            tiny_skia::Point { x: end.x, y: end.y },
                            if stops.is_empty() {
                                vec![tiny_skia::GradientStop::new(
                                    0.0,
                                    tiny_skia::Color::BLACK,
                                )]
                            } else {
                                stops
                            },
                            tiny_skia::SpreadMode::Pad,
                            tiny_skia::Transform::identity(),
                        )
                        .expect("Create linear gradient")
                    }
                },
                anti_alias: true,
                ..tiny_skia::Paint::default()
            },
            tiny_skia::FillRule::EvenOdd,
            transform,
            clip_mask,
        );

        if border_width > 0.0 {
            // Border path is offset by half the border width
            let border_bounds = Rectangle {
                x: quad.bounds.x + border_width / 2.0,
                y: quad.bounds.y + border_width / 2.0,
                width: quad.bounds.width - border_width,
                height: quad.bounds.height - border_width,
            };

            // Make sure the border radius is correct
            let mut border_radius = <[f32; 4]>::from(quad.border.radius);
            let mut is_simple_border = true;

            for radius in &mut border_radius {
                *radius = if *radius == 0.0 {
                    // Path should handle this fine
                    0.0
                } else if *radius > border_width / 2.0 {
                    *radius - border_width / 2.0
                } else {
                    is_simple_border = false;
                    0.0
                }
                .min(border_bounds.width / 2.0)
                .min(border_bounds.height / 2.0);
            }

            let paint = tiny_skia::Paint {
                shader: tiny_skia::Shader::SolidColor(into_color(
                    quad.border.color,
                )),
                anti_alias: true,
                ..tiny_skia::Paint::default()
            };

            // Stroking a path works well in this case
            if is_simple_border {
                let border_path =
                    rounded_rectangle(border_bounds, border_radius);

                pixels.stroke_path(
                    &border_path,
                    &paint,
                    &tiny_skia::Stroke {
                        width: border_width,
                        ..tiny_skia::Stroke::default()
                    },
                    transform,
                    clip_mask,
                );
            } else {
                // A corner tighter than its border has a square one inside,
                // which no stroke draws: fill what is between the two.
                let inside = Rectangle {
                    x: quad.bounds.x + border_width,
                    y: quad.bounds.y + border_width,
                    width: quad.bounds.width - 2.0 * border_width,
                    height: quad.bounds.height - 2.0 * border_width,
                };
                let mut ring = tiny_skia::PathBuilder::new();
                ring.push_path(&path);
                if inside.width > 0.0 && inside.height > 0.0 {
                    ring.push_path(&rounded_rectangle(
                        inside,
                        fill_border_radius
                            .map(|radius| (radius - border_width).max(0.0)),
                    ));
                }
                if let Some(ring) = ring.finish() {
                    pixels.fill_path(
                        &ring,
                        &paint,
                        tiny_skia::FillRule::EvenOdd,
                        transform,
                        clip_mask,
                    );
                }
            }
        }
    }

    /// Draws triangles of plain colors. Nothing in Cove asks for others.
    pub fn draw_mesh(
        &mut self,
        mesh: &Mesh,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        layer_bounds: Rectangle,
    ) {
        let Mesh::Solid {
            buffers,
            transformation: mesh_transform,
            clip_bounds,
        } = mesh
        else {
            return;
        };
        if buffers.vertices.is_empty() || buffers.indices.len() < 3 {
            return;
        }
        let combined = transformation * *mesh_transform;
        let Some(clip) = (*clip_bounds * combined).intersection(&layer_bounds)
        else {
            return;
        };
        let pw = pixels.width() as i32;
        let ph = pixels.height() as i32;
        let clip_x0 = (clip.x.floor() as i32).max(0);
        let clip_y0 = (clip.y.floor() as i32).max(0);
        let clip_x1 = ((clip.x + clip.width).ceil() as i32).min(pw);
        let clip_y1 = ((clip.y + clip.height).ceil() as i32).min(ph);
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return;
        }

        let tx = into_transform(combined);
        let stride = pixels.width() as usize;
        let data = pixels.pixels_mut();

        let map_pt = |pos: [f32; 2]| -> (f32, f32) {
            let mut p = tiny_skia::Point::from_xy(pos[0], pos[1]);
            tx.map_point(&mut p);
            (p.x, p.y)
        };
        let is_top_left = |a: (f32, f32), b: (f32, f32)| -> bool {
            b.1 < a.1 || (b.1 == a.1 && b.0 > a.0)
        };

        for tri in buffers.indices.chunks_exact(3) {
            let Some(v0) = buffers.vertices.get(tri[0] as usize) else {
                continue;
            };
            let Some(v1) = buffers.vertices.get(tri[1] as usize) else {
                continue;
            };
            let Some(v2) = buffers.vertices.get(tri[2] as usize) else {
                continue;
            };
            let p0 = map_pt(v0.position);
            let mut p1 = map_pt(v1.position);
            let mut p2 = map_pt(v2.position);
            let c0 = v0.color.components();
            let mut c1 = v1.color.components();
            let mut c2 = v2.color.components();

            let mut area =
                (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
            if area.abs() < 1e-6 {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut p1, &mut p2);
                std::mem::swap(&mut c1, &mut c2);
                area = -area;
            }
            let min_x = (p0.0.min(p1.0).min(p2.0).floor() as i32).max(clip_x0);
            let max_x = (p0.0.max(p1.0).max(p2.0).ceil() as i32).min(clip_x1);
            let min_y = (p0.1.min(p1.1).min(p2.1).floor() as i32).max(clip_y0);
            let max_y = (p0.1.max(p1.1).max(p2.1).ceil() as i32).min(clip_y1);
            if min_x >= max_x || min_y >= max_y {
                continue;
            }

            let inv_area = 1.0 / area;
            // Edges: e0 = p1->p2 (opposite v0), e1 = p2->p0 (opposite v1), e2 = p0->p1 (opposite v2).
            let tl0 = is_top_left(p1, p2);
            let tl1 = is_top_left(p2, p0);
            let tl2 = is_top_left(p0, p1);
            let dx0 = p2.0 - p1.0;
            let dy0 = p2.1 - p1.1;
            let dx1 = p0.0 - p2.0;
            let dy1 = p0.1 - p2.1;
            let dx2 = p1.0 - p0.0;
            let dy2 = p1.1 - p0.1;

            for py in min_y..max_y {
                let y = py as f32 + 0.5;
                let row = py as usize * stride;
                for px in min_x..max_x {
                    let x = px as f32 + 0.5;
                    let e0 = dx0 * (y - p1.1) - dy0 * (x - p1.0);
                    if if tl0 { e0 < 0.0 } else { e0 <= 0.0 } {
                        continue;
                    }
                    let e1 = dx1 * (y - p2.1) - dy1 * (x - p2.0);
                    if if tl1 { e1 < 0.0 } else { e1 <= 0.0 } {
                        continue;
                    }
                    let e2 = dx2 * (y - p0.1) - dy2 * (x - p0.0);
                    if if tl2 { e2 < 0.0 } else { e2 <= 0.0 } {
                        continue;
                    }
                    let w0 = e0 * inv_area;
                    let w1 = e1 * inv_area;
                    let w2 = e2 * inv_area;
                    let a =
                        (c0[3] * w0 + c1[3] * w1 + c2[3] * w2).clamp(0.0, 1.0);
                    if a <= 0.0 {
                        continue;
                    }
                    let r =
                        (c0[0] * w0 + c1[0] * w1 + c2[0] * w2).clamp(0.0, 1.0);
                    let g =
                        (c0[1] * w0 + c1[1] * w1 + c2[1] * w2).clamp(0.0, 1.0);
                    let b =
                        (c0[2] * w0 + c1[2] * w1 + c2[2] * w2).clamp(0.0, 1.0);
                    let dst = data[row + px as usize];
                    let inv_a = 1.0 - a;
                    let out_a = (a + (f32::from(dst.alpha()) / 255.0) * inv_a)
                        .clamp(0.0, 1.0);
                    // The picture holds blue where `tiny_skia` says red.
                    let out_b = (b * a
                        + (f32::from(dst.red()) / 255.0) * inv_a)
                        .clamp(0.0, out_a);
                    let out_g = (g * a
                        + (f32::from(dst.green()) / 255.0) * inv_a)
                        .clamp(0.0, out_a);
                    let out_r = (r * a
                        + (f32::from(dst.blue()) / 255.0) * inv_a)
                        .clamp(0.0, out_a);
                    let a8 = (out_a * 255.0).round() as u8;
                    let b8 = ((out_b * 255.0).round() as u8).min(a8);
                    let g8 = ((out_g * 255.0).round() as u8).min(a8);
                    let r8 = ((out_r * 255.0).round() as u8).min(a8);
                    if let Some(px_color) =
                        tiny_skia::PremultipliedColorU8::from_rgba(
                            b8, g8, r8, a8,
                        )
                    {
                        data[row + px as usize] = px_color;
                    }
                }
            }
        }
    }

    pub fn draw_text(
        &mut self,
        text: &Text,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: &mut tiny_skia::Mask,
        clip_bounds: Rectangle,
    ) {
        match text {
            Text::Paragraph {
                paragraph,
                position,
                color,
                clip_bounds: local_clip_bounds,
                transformation: local_transformation,
            } => {
                let transformation = transformation * *local_transformation;
                let Some(clip_bounds) = clip_bounds
                    .intersection(&(*local_clip_bounds * transformation))
                else {
                    return;
                };

                let physical_bounds =
                    Rectangle::new(*position, paragraph.min_bounds)
                        * transformation;

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask =
                    mask_for(clip_mask, clip_bounds, physical_bounds);

                self.text_pipeline.draw_paragraph(
                    paragraph,
                    *position,
                    *color,
                    pixels,
                    clip_mask,
                    transformation,
                );
            }
            Text::Editor {
                editor,
                position,
                color,
                clip_bounds: local_clip_bounds,
                transformation: local_transformation,
            } => {
                let transformation = transformation * *local_transformation;
                let Some(clip_bounds) = clip_bounds
                    .intersection(&(*local_clip_bounds * transformation))
                else {
                    return;
                };

                let physical_bounds =
                    Rectangle::new(*position, editor.bounds) * transformation;

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask =
                    mask_for(clip_mask, clip_bounds, physical_bounds);

                self.text_pipeline.draw_editor(
                    editor,
                    *position,
                    *color,
                    pixels,
                    clip_mask,
                    transformation,
                );
            }
            Text::Cached {
                content,
                bounds,
                color,
                size,
                line_height,
                font,
                align_x,
                align_y,
                shaping,
                clip_bounds: local_clip_bounds,
            } => {
                let Some(clip_bounds) = clip_bounds
                    .intersection(&(*local_clip_bounds * transformation))
                else {
                    return;
                };

                self.text_pipeline.draw_cached(
                    content,
                    *bounds,
                    *color,
                    *size,
                    *line_height,
                    *font,
                    *align_x,
                    *align_y,
                    *shaping,
                    pixels,
                    clip_mask,
                    clip_bounds,
                    transformation,
                );
            }
        }
    }

    pub fn draw_primitive(
        &mut self,
        primitive: &Primitive,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: &mut tiny_skia::Mask,
        clip_bounds: Rectangle,
    ) {
        match primitive {
            Primitive::Fill { path, paint, rule } => {
                let physical_bounds = {
                    let bounds = path.bounds();

                    Rectangle {
                        x: bounds.x(),
                        y: bounds.y(),
                        width: bounds.width(),
                        height: bounds.height(),
                    } * transformation
                };

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&clip_bounds))
                    .then_some(clip_mask as &_);

                pixels.fill_path(
                    path,
                    paint,
                    *rule,
                    into_transform(transformation),
                    clip_mask,
                );
            }
            Primitive::Stroke {
                path,
                paint,
                stroke,
            } => {
                let physical_bounds = {
                    let bounds = path.bounds();

                    Rectangle {
                        x: bounds.x() - stroke.width / 2.0,
                        y: bounds.y() - stroke.width / 2.0,
                        width: bounds.width() + stroke.width,
                        height: bounds.height() + stroke.width,
                    } * transformation
                };

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&clip_bounds))
                    .then_some(clip_mask as &_);

                pixels.stroke_path(
                    path,
                    paint,
                    stroke,
                    into_transform(transformation),
                    clip_mask,
                );
            }
        }
    }

    pub fn draw_image(
        &mut self,
        image: &Image,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: &mut tiny_skia::Mask,
        clip_bounds: Rectangle,
    ) {
        let Image {
            image,
            bounds,
            clip_bounds: own_clip_bounds,
        } = image;

        let Some(clip_bounds) =
            clip_bounds.intersection(&(*own_clip_bounds * transformation))
        else {
            return;
        };

        let physical_bounds = *bounds * transformation;
        // Clip the footprint that reaches the pane during a turn.
        let footprint = physical_bounds.rotate(image.rotation);

        if !clip_bounds.intersects(&footprint) {
            return;
        }

        let clip_mask = if image.border_radius == border::Radius::default() {
            mask_for(clip_mask, clip_bounds, footprint)
        } else {
            adjust_clip_mask(clip_mask, clip_bounds);

            let most = own_clip_bounds.width.min(own_clip_bounds.height) / 2.0;
            let radius = <[f32; 4]>::from(image.border_radius)
                .map(|radius| radius.min(most));
            clip_mask.intersect_path(
                &rounded_rectangle(*own_clip_bounds, radius),
                tiny_skia::FillRule::Winding,
                true,
                into_transform(transformation),
            );
            Some(&*clip_mask)
        };

        let center = physical_bounds.center();
        let transform = into_transform(transformation).post_rotate_at(
            f32::from(image.rotation).to_degrees(),
            center.x,
            center.y,
        );

        self.raster_pipeline.draw(
            &image.handle,
            image.filter_method,
            *bounds,
            image.opacity,
            pixels,
            transform,
            clip_mask,
        );
    }

    pub fn trim(&mut self) {
        self.text_pipeline.trim_cache();
        self.raster_pipeline.trim_cache();
    }
}

pub fn into_color(color: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(color.b, color.g, color.r, color.a)
        .expect("Convert color from iced to tiny_skia")
}

fn into_transform(transformation: Transformation) -> tiny_skia::Transform {
    let translation = transformation.translation();

    tiny_skia::Transform {
        sx: transformation.scale_factor(),
        kx: 0.0,
        ky: 0.0,
        sy: transformation.scale_factor(),
        tx: translation.x,
        ty: translation.y,
    }
}

fn rounded_rectangle(
    bounds: Rectangle,
    border_radius: [f32; 4],
) -> tiny_skia::Path {
    let [top_left, top_right, bottom_right, bottom_left] = border_radius;

    if top_left == 0.0
        && top_right == 0.0
        && bottom_right == 0.0
        && bottom_left == 0.0
    {
        return tiny_skia::PathBuilder::from_rect(
            tiny_skia::Rect::from_xywh(
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            )
            .expect("Build quad rectangle"),
        );
    }

    if top_left == top_right
        && top_left == bottom_right
        && top_left == bottom_left
        && top_left == bounds.width / 2.0
        && top_left == bounds.height / 2.0
    {
        return tiny_skia::PathBuilder::from_circle(
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
            top_left,
        )
        .expect("Build circle path");
    }

    let mut builder = tiny_skia::PathBuilder::new();

    builder.move_to(bounds.x + top_left, bounds.y);
    builder.line_to(bounds.x + bounds.width - top_right, bounds.y);

    if top_right > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bounds.width - top_right,
            bounds.y,
            bounds.x + bounds.width,
            bounds.y + top_right,
        );
    }

    maybe_line_to(
        &mut builder,
        bounds.x + bounds.width,
        bounds.y + bounds.height - bottom_right,
    );

    if bottom_right > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bounds.width,
            bounds.y + bounds.height - bottom_right,
            bounds.x + bounds.width - bottom_right,
            bounds.y + bounds.height,
        );
    }

    maybe_line_to(
        &mut builder,
        bounds.x + bottom_left,
        bounds.y + bounds.height,
    );

    if bottom_left > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bottom_left,
            bounds.y + bounds.height,
            bounds.x,
            bounds.y + bounds.height - bottom_left,
        );
    }

    maybe_line_to(&mut builder, bounds.x, bounds.y + top_left);

    if top_left > 0.0 {
        arc_to(
            &mut builder,
            bounds.x,
            bounds.y + top_left,
            bounds.x + top_left,
            bounds.y,
        );
    }

    builder.finish().expect("Build rounded rectangle path")
}

fn maybe_line_to(path: &mut tiny_skia::PathBuilder, x: f32, y: f32) {
    if path.last_point() != Some(tiny_skia::Point { x, y }) {
        path.line_to(x, y);
    }
}

/// A quarter of a circle, clockwise.
fn arc_to(
    path: &mut tiny_skia::PathBuilder,
    x_from: f32,
    y_from: f32,
    x_to: f32,
    y_to: f32,
) {
    // How far along its tangents a curve bends to follow one: 4/3 (√2 − 1).
    const BEND: f32 = 0.552_284_8;

    let (dx, dy) = (x_to - x_from, y_to - y_from);
    // It leaves its start along the edge it came by: a top right or a bottom
    // left corner sideways, the others up or down.
    let (from, to) = if (dx > 0.0) == (dy > 0.0) {
        ((dx * BEND, 0.0), (0.0, dy * BEND))
    } else {
        ((0.0, dy * BEND), (dx * BEND, 0.0))
    };
    path.cubic_to(
        x_from + from.0,
        y_from + from.1,
        x_to - to.0,
        y_to - to.1,
        x_to,
        y_to,
    );
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let x = ((x - a) / (b - a)).clamp(0.0, 1.0);

    x * x * (3.0 - 2.0 * x)
}

fn rounded_box_sdf(
    to_center: Vector,
    size: tiny_skia::Size,
    radii: &[f32],
) -> f32 {
    let radius = match (to_center.x > 0.0, to_center.y > 0.0) {
        (true, true) => radii[2],
        (true, false) => radii[1],
        (false, true) => radii[3],
        (false, false) => radii[0],
    };

    let x = (to_center.x.abs() - size.width() + radius).max(0.0);
    let y = (to_center.y.abs() - size.height() + radius).max(0.0);

    (x.powf(2.0) + y.powf(2.0)).sqrt() - radius
}

/// The mask that keeps what is drawn at `drawn` inside `clip_bounds`, where it
/// reaches out of them.
pub fn mask_for(
    clip_mask: &mut tiny_skia::Mask,
    clip_bounds: Rectangle,
    drawn: Rectangle,
) -> Option<&tiny_skia::Mask> {
    if drawn.is_within(&clip_bounds) {
        return None;
    }

    adjust_clip_mask(clip_mask, clip_bounds);
    Some(clip_mask)
}

pub fn adjust_clip_mask(clip_mask: &mut tiny_skia::Mask, bounds: Rectangle) {
    clip_mask.clear();

    let path = {
        let mut builder = tiny_skia::PathBuilder::new();
        builder.push_rect(
            tiny_skia::Rect::from_xywh(
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            )
            .unwrap(),
        );

        builder.finish().unwrap()
    };

    clip_mask.fill_path(
        &path,
        tiny_skia::FillRule::EvenOdd,
        false,
        tiny_skia::Transform::default(),
    );
}
