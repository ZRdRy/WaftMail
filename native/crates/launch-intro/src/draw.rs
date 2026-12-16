// The scene's drawing, written once and compiled for each canvas (lib.rs `scene_cg` and
// `scene_skia`): each includes this file after importing its backend's `canvas` and `text`
// modules and their `color`, `Canvas`, `Gradient`, `Path` and `Shadow`.

/// Fills a brush stroke along `at` between `s0` and `s1` whose thickness follows `width_at`
/// (0..1 over the drawn part), so it tapers to a point at both ends.
fn ribbon(
    cv: &Canvas,
    fill: canvas::Color,
    at: impl Fn(f64) -> Point,
    width_at: impl Fn(f64) -> f64,
    s0: f64,
    s1: f64,
    steps: usize,
) {
    if s1 - s0 < 0.002 {
        return;
    }
    let mut left = Vec::with_capacity(steps + 1);
    let mut right = Vec::with_capacity(steps + 1);
    let eps = 0.004;
    for i in 0..=steps {
        let v = i as f64 / steps as f64;
        let s = lerp(s0, s1, v);
        let p = at(s);
        let a = at(s - eps);
        let b = at(s + eps);
        let tx = b.x - a.x;
        let ty = b.y - a.y;
        let len = match tx.hypot(ty) {
            l if l == 0.0 || l.is_nan() => 1.0,
            l => l,
        };
        let half = width_at(v) / 2.0;
        let nx = (-ty / len) * half;
        let ny = (tx / len) * half;
        left.push(Point { x: p.x + nx, y: p.y + ny });
        right.push(Point { x: p.x - nx, y: p.y - ny });
    }
    let mut path = Path::new();
    path.move_to(left[0].x, left[0].y);
    for p in &left[1..] {
        path.line_to(p.x, p.y);
    }
    for p in right.iter().rev() {
        path.line_to(p.x, p.y);
    }
    path.close();
    cv.fill_path(&path, fill);
}

fn rounded_rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Path {
    let mut p = Path::new();
    p.move_to(x + r, y);
    p.arc_to(x + w, y, x + w, y + h, r);
    p.arc_to(x + w, y + h, x, y + h, r);
    p.arc_to(x, y + h, x, y, r);
    p.arc_to(x, y, x + w, y, r);
    p.close();
    p
}

fn fold_path(p: &mut Path, drop: f64) {
    p.move_to(-168.0, -92.0 + drop);
    p.arc_to(0.0, 30.0 + drop, 168.0, -92.0 + drop, 24.0);
    p.line_to(168.0, -92.0 + drop);
}

/// The letter, 300 by 200 around the origin. `shadow_scale` is device pixels per unit of
/// shadow; pass 0 for the distant letters, which cast none and carry no fine detail.
fn draw_letter(cv: &Canvas, palette: &Palette, shadow_scale: f64) {
    cv.save();
    cv.transform(1.0, 0.0, LEAN, 1.0, 0.0, 0.0);
    let paper = Gradient::Linear { x0: 0.0, y0: -100.0, x1: 0.0, y1: 100.0 };
    let stops = [(0.0, color(palette.paper_top.rgb(), 1.0)), (1.0, color(palette.paper_bottom.rgb(), 1.0))];
    let body = rounded_rect(-150.0, -100.0, 300.0, 200.0, 31.0);
    if shadow_scale > 0.0 {
        let shadow = Shadow {
            offset_x: 0.0,
            offset_y: 16.0 * shadow_scale,
            blur: 34.0 * shadow_scale,
            color: color(palette.shadow.rgb(), palette.shadow.alpha()),
        };
        cv.fill_path_gradient(&body, &paper, &stops, Some(&shadow));
    } else {
        cv.fill_path_gradient(&body, &paper, &stops, None);
    }

    cv.clip(&body);
    cv.set_round_lines();
    if shadow_scale > 0.0 {
        // The flap sits on top of the body: it catches the light and shades what is under it.
        let mut flap = Path::new();
        fold_path(&mut flap, 0.0);
        flap.line_to(168.0, -120.0);
        flap.line_to(-168.0, -120.0);
        flap.close();
        cv.fill_path(&flap, color(palette.paper_top.rgb(), 1.0));
        for (drop, width, alpha) in [(13.0, 16.0, 0.045), (8.0, 12.0, 0.07)] {
            let mut crease = Path::new();
            fold_path(&mut crease, drop);
            cv.stroke_path(&crease, color(palette.crease.rgb(), alpha), width);
        }
    }
    let mut fold = Path::new();
    fold_path(&mut fold, 0.0);
    cv.stroke_path(&fold, color(palette.fold.rgb(), 1.0), 13.0);
    cv.restore();
}

pub(super) fn draw(cv: &Canvas, frame: &Frame, text: &mut text::TextCache) {
    let w = frame.width as f64;
    let h = frame.height as f64;
    let dpr = frame.dpr as f64;
    let t = frame.time as f64;
    let exit_at = frame.exit_at as f64;
    let palette = palette(frame.dark);
    let ink = palette.ink.rgb();
    let out = (t - exit_at).max(0.0);
    let leaving = clamp01(out / EXIT);

    cv.transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    if leaving >= 1.0 {
        return;
    }

    let Layout64 { unit: u, center_x: cx, center_y: cy, word_baseline, tagline_baseline, .. } = layout64(w, h);
    let env_width = 216.0 * u;
    let k = env_width / 300.0;
    // The scene only answers the pointer once everything has landed.
    let lean = smoothstep(2.2, 3.2, t) * (1.0 - smoothstep(0.0, 0.3, out));
    let px = frame.pointer_x as f64 * lean;
    let py = frame.pointer_y as f64 * lean;

    // --- Sky -------------------------------------------------------------------------------
    cv.fill_rect_gradient(
        0.0,
        0.0,
        w,
        h,
        &Gradient::Linear { x0: 0.0, y0: 0.0, x1: 0.0, y1: h },
        &[(0.0, color(palette.sky_top.rgb(), 1.0)), (1.0, color(palette.sky_bottom.rgb(), 1.0))],
    );
    // It opens a shade darker and brightens, like a morning.
    let dusk = 0.3 * (1.0 - smoothstep(0.0, 1.1, t));
    if dusk > 0.004 {
        cv.fill_rect(0.0, 0.0, w, h, color([0, 6, 40], dusk));
    }

    // --- Where the letter is -----------------------------------------------------------------
    let enter = clamp01((t - ENTER_START) / ENTER_DURATION);
    let glide = 1.0 - (1.0 - enter).powf(3.6);
    let flight = |s: f64| {
        cubic(
            Point { x: -0.75 * env_width, y: cy + 0.34 * h },
            Point { x: 0.16 * w, y: cy + 0.44 * h },
            Point { x: cx - 0.2 * w, y: cy - 0.09 * h },
            Point { x: cx, y: cy },
            s,
        )
    };
    let landed = (t - (ENTER_START + 0.62)).max(0.0);
    // A sheet of paper settling: it overshoots its tilt, then rocks to rest.
    let rock = (-3.2 * landed).exp() * (6.8 * landed).sin();
    let hover = smoothstep(1.3, 2.2, t);
    let blown = ease_in_cubic(clamp01(out / 0.72));

    let pos = flight(glide);
    let env_x = pos.x + rock * 9.0 * u + px * 10.0 * u + blown * (0.62 * w + env_width);
    let env_y = pos.y + hover * (t * 2.1).sin() * 3.4 * u - rock * 8.0 * u + py * 7.0 * u - blown * 0.13 * h;
    let env_angle = lerp(-0.5, REST_ANGLE, ease_out_cubic(enter))
        + rock * 0.09
        + hover * (t * 1.55 + 0.8).sin() * 0.013
        + px * 0.024
        - blown * 0.3;
    let env_scale = lerp(0.7, 1.0, ease_out_cubic(enter)) * k;
    let env_alpha = smoothstep(0.0, 0.07, enter) * (1.0 - smoothstep(0.44, 0.72, out));

    // Light gathers behind the letter once it arrives.
    let glow_alpha = palette.glow_alpha * smoothstep(0.7, 1.9, t) * (1.0 - leaving);
    if glow_alpha > 0.004 {
        let radius = 360.0 * u;
        let gx = cx + px * 18.0 * u;
        let gy = cy + 30.0 * u + py * 12.0 * u;
        let glow = palette.glow.rgb();
        cv.fill_rect_gradient(
            gx - radius,
            gy - radius,
            radius * 2.0,
            radius * 2.0,
            &Gradient::Radial { x0: gx, y0: gy, r0: 0.0, x1: gx, y1: gy, r1: radius },
            &[
                (0.0, color(glow, glow_alpha)),
                (0.55, color(glow, glow_alpha * 0.32)),
                (1.0, color(glow, 0.0)),
            ],
        );
    }

    // --- Wind ----------------------------------------------------------------------------------
    // The breeze picks up into a gust as the sky clears.
    let wind = t + frame.drift as f64 + 1.9 * out * out + 0.5 * out;
    let breeze = smoothstep(0.0, 0.7, t);
    for current in &CURRENTS {
        let turn = (wind - current.delay) * current.speed;
        if turn < 0.0 {
            continue;
        }
        let head = (turn % CURRENT_CYCLE) - 0.1;
        let from = (head - 0.62).max(0.0);
        let to = head.min(1.0);
        if to - from < 0.02 {
            continue;
        }
        let [ax, ay, bx, by, c1x, c1y, dx, dy] = current.path;
        let along = |s: f64| {
            cubic(
                Point { x: ax * w, y: ay * h },
                Point { x: bx * w, y: by * h },
                Point { x: c1x * w, y: c1y * h },
                Point { x: dx * w, y: dy * h },
                s,
            )
        };
        // Nested strokes stand in for a soft edge.
        for core in [1.0, 0.82, 0.64, 0.46, 0.28] {
            ribbon(
                cv,
                color(ink, (current.alpha / 3.4) * breeze),
                along,
                |v| current.width * core * u * (PI * v.powf(0.75)).sin().powf(1.4),
                from,
                to,
                36,
            );
        }
    }

    for mote in &sky().motes {
        let x = -0.05 * w + wrap(wind * mote.speed + mote.offset) * 1.1 * w;
        let y = mote.y * h + (wind * 0.9 + mote.phase).sin() * 16.0 * u;
        let twinkle = 0.62 + 0.38 * (wind * 2.2 + mote.phase * 3.0).sin();
        let alpha = mote.alpha * twinkle * smoothstep(0.0, 0.5, t - 0.4 * (x / w));
        if alpha < 0.01 {
            continue;
        }
        let mut dot = Path::new();
        dot.circle(x - px * 4.0 * u, y - py * 3.0 * u, mote.radius * u);
        cv.fill_path(&dot, color(ink, alpha));
    }

    for (i, far) in FAR_LETTERS.iter().enumerate() {
        let i = i as f64;
        let size = far.size * env_width;
        let x = -0.12 * w + wrap(wind * far.speed + far.offset) * 1.24 * w;
        let y = far.y * h + (wind * far.sway + i * 1.7).sin() * 9.0 * u;
        let alpha = far.alpha * smoothstep(0.1, 1.0, t);
        if alpha < 0.01 {
            continue;
        }
        cv.save();
        cv.set_global_alpha(alpha);
        // Farther letters shift less against the pointer than the one in front.
        cv.translate(x - px * 14.0 * u * far.depth, y - py * 9.0 * u * far.depth);
        cv.rotate(far.tilt + (wind * far.sway * 0.7 + i).sin() * 0.14);
        cv.scale(size / 300.0, size / 300.0);
        draw_letter(cv, palette, 0.0);
        cv.restore();
    }

    let part = 58.0 * u * smoothstep(0.8, 1.7, t) * (1.0 - smoothstep(0.0, 0.4, out));
    let part_radius = env_width * 0.8;
    cv.set_round_lines();
    for streak in &sky().streaks {
        let length = streak.length * w;
        let travel = w * 1.2 + length;
        let head = -0.1 * w + wrap(wind * streak.speed + streak.offset) * travel;
        let tail = head - length;
        if tail > w || head < 0.0 {
            continue;
        }
        // The wind arrives from the left edge rather than appearing everywhere at once.
        let arrive = smoothstep(0.0, 0.42, t - 0.34 * (head / w).max(0.0));
        let alpha = streak.alpha * arrive;
        if alpha < 0.01 {
            continue;
        }

        let base_y = streak.y * h;
        let line_at = |x: f64| {
            let mut y = base_y + streak.wave * u * (x * 0.0052 + streak.phase + wind * 0.9).sin();
            if part > 0.5 {
                // Air parts around the letter and closes behind it.
                let dx = x - env_x;
                let dy = y - env_y;
                let side = dy / (dy * dy + (part_radius * 0.3).powi(2)).sqrt();
                y += (part * side * part_radius * part_radius)
                    / (dx * dx * 0.55 + dy * dy + part_radius * part_radius * 0.6);
            }
            y
        };
        let tail_y = line_at(tail);
        let head_y = line_at(head);
        let mut path = Path::new();
        path.move_to(tail, tail_y);
        let segments = 12;
        for i in 1..=segments {
            let x = lerp(tail, head, i as f64 / segments as f64);
            path.line_to(x, line_at(x));
        }
        cv.stroke_path_gradient(
            &path,
            &Gradient::Linear { x0: tail, y0: tail_y, x1: head, y1: head_y },
            &[(0.0, color(ink, 0.0)), (0.7, color(ink, alpha * 0.75)), (1.0, color(ink, alpha))],
            streak.width * u,
        );
    }

    // --- The draught that carries the letter in ------------------------------------------------
    let wake = 1.0 - smoothstep(1.3, 1.85, t);
    if wake > 0.01 && enter > 0.0 {
        // (shift, lag, reach, width, alpha)
        let trails = [(-42.0, 0.06, 0.36, 5.5, 0.5), (4.0, 0.02, 0.46, 8.5, 0.62), (46.0, 0.1, 0.32, 4.5, 0.42)];
        for (shift, lag, reach, width, alpha) in trails {
            let progress = |lag: f64| 1.0 - (1.0 - clamp01((t - ENTER_START - lag) / ENTER_DURATION)).powf(3.6);
            let head = progress(lag);
            let tail = progress(lag + reach);
            let along = |s: f64| {
                let p = flight(s);
                let q = flight((s + 0.01).min(1.0));
                let len = match (q.x - p.x).hypot(q.y - p.y) {
                    l if l == 0.0 || l.is_nan() => 1.0,
                    l => l,
                };
                // Offset sideways from the flight path, converging on the letter.
                let spread = shift * u * (1.0 - s * 0.55);
                Point { x: p.x - ((q.y - p.y) / len) * spread, y: p.y + ((q.x - p.x) / len) * spread }
            };
            ribbon(
                cv,
                color(ink, alpha * wake),
                along,
                |v| width * u * (PI * v.powf(0.8)).sin().powf(1.25),
                tail,
                head,
                30,
            );
        }
    }

    // --- Letter and the mark beneath it ---------------------------------------------------------
    if env_alpha > 0.004 {
        cv.save();
        cv.set_global_alpha(env_alpha);
        cv.translate(env_x, env_y);
        cv.rotate(env_angle);
        cv.scale(env_scale, env_scale);

        let stroke = ease_out_cubic(clamp01((t - SWOOSH_START) / SWOOSH_DURATION));
        if stroke > 0.0 {
            ribbon(
                cv,
                color(ink, 1.0),
                |s| cubic(SWOOSH[0], SWOOSH[1], SWOOSH[2], SWOOSH[3], s),
                |v| {
                    let s = v * stroke;
                    let body = 10.5 * (PI * s.powf(0.62)).sin().powf(1.15);
                    // Keep the moving tip pointed while the stroke is still being drawn.
                    body * ((1.0 - v) / 0.16 + if stroke > 0.995 { 1.0 } else { 0.0 }).min(1.0)
                },
                0.0,
                stroke,
                26,
            );
        }
        draw_letter(cv, palette, u * dpr);
        cv.restore();
    }

    // --- Wordmark ------------------------------------------------------------------------------
    let size = 46.0 * u;
    let tracking = size * 0.035;
    let letters: Vec<char> = WORDMARK.chars().collect();
    let total = text.wordmark(size, WORDMARK).width + tracking * (letters.len() - 1) as f64;
    cv.save();
    cv.translate(cx - total / 2.0 + px * 4.0 * u, word_baseline + py * 3.0 * u);
    cv.transform(1.0, 0.0, LEAN, 1.0, 0.0, 0.0);
    for (i, letter) in letters.iter().enumerate() {
        let n = i as f64;
        let rise = ease_out_cubic(clamp01((t - WORD_START - n * LETTER_STAGGER) / LETTER_DURATION));
        if rise <= 0.0 {
            continue;
        }
        // The gust takes the last letter first, so the word peels away downwind.
        let gone = ease_in_cubic(clamp01((out - (letters.len() - 1 - i) as f64 * 0.035) / 0.42));
        let alpha = rise * (1.0 - gone);
        if alpha < 0.01 {
            continue;
        }
        // Each letter sits where `measureText` of the letters before it ends.
        let prefix: String = letters[..i].iter().collect();
        let x = text.wordmark(size, &prefix).width + tracking * n - (1.0 - rise) * 22.0 * u + gone * 130.0 * u;
        let mut buf = [0u8; 4];
        text.wordmark(size, letter.encode_utf8(&mut buf)).draw(cv, x, -gone * 10.0 * u, color(ink, alpha));
    }
    cv.restore();

    // --- Tagline -------------------------------------------------------------------------------
    let said = ease_out_cubic(clamp01((t - TAGLINE_START) / TAGLINE_DURATION));
    let unsaid = ease_in_cubic(clamp01(out / 0.36));
    let tagline_alpha = 0.86 * said * (1.0 - unsaid);
    if tagline_alpha > 0.01 {
        let small = 15.5 * u;
        let y = tagline_baseline + (1.0 - said) * 8.0 * u + py * 2.0 * u;
        let shift = px * 3.0 * u + unsaid * 70.0 * u;
        let fill = color(ink, tagline_alpha);
        let tagline = frame.tagline;
        let mut buf = [0u8; 4];
        if tagline.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}')) {
            // Chinese and Japanese are set with air between the characters.
            let gap = small * 0.34;
            let chars: Vec<char> = tagline.chars().collect();
            let span = chars.iter().fold(0.0, |sum, c| sum + text.tagline(small, c.encode_utf8(&mut buf)).width)
                + gap * (chars.len() - 1) as f64;
            let mut x = cx - span / 2.0 + shift;
            for c in &chars {
                let l = text.tagline(small, c.encode_utf8(&mut buf));
                l.draw(cv, x, y, fill);
                x += l.width + gap;
            }
        } else {
            // Latin text keeps its own letter fit.
            let l = text.tagline(small, tagline);
            l.draw(cv, (cx + shift) as f32 as f64 - (l.width as f32 / 2.0) as f64, y, fill);
        }
    }

    // --- The sky is blown aside -----------------------------------------------------------------
    if leaving > 0.0 {
        // Mostly even, so the click is answered on the very next frame.
        let sweep = lerp(leaving, ease_in_out_quad(leaving), 0.4);
        let angle: f64 = -0.2;
        let dx = angle.cos();
        let dy = angle.sin();
        // Extent of the window along the wind direction.
        let corners = [0.0, w * dx, h * dy, w * dx + h * dy];
        let near = corners.iter().copied().fold(f64::INFINITY, f64::min);
        let far = corners.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let feather = (far - near) * 0.46;
        let edge = near + sweep * (far - near + feather);
        let black = [0, 0, 0];
        cv.set_destination_out(true);
        cv.fill_rect_gradient(
            0.0,
            0.0,
            w,
            h,
            &Gradient::Linear { x0: dx * (edge - feather), y0: dy * (edge - feather), x1: dx * edge, y1: dy * edge },
            &[
                (0.0, color(black, 1.0)),
                (0.3, color(black, 0.8)),
                (0.62, color(black, 0.32)),
                (0.86, color(black, 0.07)),
                (1.0, color(black, 0.0)),
            ],
        );
        cv.set_destination_out(false);
    }
}
