// The backdrops that move with the music, compiled after `shape.wgsl`. Together they took half
// a minute to compile, so `gpu/scenes.rs` leaves a single `case` of the switch in each pipeline.

fn band(s: Shape, i: i32) -> f32 {
    let k = clamp(i, 0, 11);
    let packed = s.uv[k / 3];
    let shift = array<f32,3>(1., 256., 65536.)[k % 3];
    return (floor(packed / shift) % 256.) / 255.;
}
// Smooth loudness at `x`, from the lowest note at 0 to the highest at 1.
fn level(s: Shape, x: f32) -> f32 {
    let f = clamp(x, 0., 1.) * 11.;
    let i = i32(floor(f));
    let t = fract(f);
    // A curve through all of them, without a step at each one.
    let a = band(s, abs(i - 1));
    let b = band(s, i);
    let c = band(s, i + 1);
    let d = band(s, i + 2);
    let v = b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)));
    return clamp(v, 0., 1.);
}
// By whole numbers: with a sine, neighbours that share a corner don't always agree on it.
fn hash2(p: vec2f) -> f32 {
    let q = vec2u(vec2i(floor(p * 8.) + 4096.));
    var h = q.x * 1597334677u ^ q.y * 3812015801u;
    h = (h ^ (h >> 16u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    return f32((h ^ (h >> 16u)) >> 8u) / 16777216.;
}
fn hue(h: f32) -> vec3f {
    let k = abs(fract(vec3f(h) + vec3f(0., 2./3., 1./3.)) * 6. - 3.) - 1.;
    return mix(vec3f(1.), clamp(k, vec3f(0.), vec3f(1.)), 0.62);
}
// How far `x` is from the middle, from 0 to 1 at the farther end.
fn off(x: f32, mid: f32) -> f32 {
    return abs(x - mid) / max(mid, 1. - mid);
}
// Loudness at `x` with the high notes lifted, so that no end of the drawing is left empty.
fn loud(s: Shape, x: f32) -> f32 {
    let m = band(s, 1) + band(s, 4) + band(s, 7) + band(s, 10);
    return clamp(level(s, x) * (0.86 + 0.3 * x) + 0.05 * m, 0., 1.);
}
fn noise2(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    return mix(
        mix(hash2(i), hash2(i + vec2f(1., 0.)), u.x),
        mix(hash2(i + vec2f(0., 1.)), hash2(i + vec2f(1., 1.)), u.x), u.y);
}
fn cloud(p: vec2f) -> f32 {
    let q = mat2x2f(0.8, -0.6, 0.6, 0.8) * p;
    return noise2(p) * 0.53 + noise2(q * 2.03 + 7.) * 0.29 + noise2(p * 4.1 + 3.) * 0.18;
}
// What is left of one part while all of them leave: `turn` is when it goes, the first at 1 and the
// last at 0, and `slow` what each takes. Whole with all of its life, and nothing without.
fn stay(live: f32, turn: f32, slow: f32) -> f32 {
    let from1 = clamp(turn, 0., 1.) * (1. - slow);
    return smoothstep(from1, from1 + slow, live);
}
// The last glow of what goes out.
fn spark(here: f32) -> f32 {
    return here * (1. + 2. * (1. - here));
}
// Drawn in from both ends to the middle, with `x` from 0 to 1.
fn inwards(x: f32, live: f32) -> f32 {
    return 1. - smoothstep(live * 1.35 - 0.3, live * 1.35, x);
}
// Leaves from 0 to 1.
fn wipe(x: f32, live: f32) -> f32 {
    return smoothstep(1. - live * 1.3, 1.3 - live * 1.3, x);
}
// Premultiplied color of a pixel.
fn scene(whole: Shape, pos: vec2f) -> vec4f {
    var s = whole;
    var at = pos - s.rect.xy;
    var size = max(s.rect.zw - s.rect.xy, vec2f(1.));
    // Turned with the clock, a quarter each time: what stood on the ground stands on the left,
    // hangs from the top, or stands on the right.
    let quarter = i32(s.pad) / 256;
    if (quarter == 2) { at = size - at; }
    if (quarter == 1) { at = vec2f(at.y, size.x - at.x); }
    if (quarter == 3) { at = vec2f(size.y - at.y, at.x); }
    if (quarter % 2 == 1) { size = size.yx; }
    s.rect = vec4f(0., 0., size);
    let px = G.ppp;
    let kind = i32(s.pad) % 256;
    // How it's placed: rainbow, how far up, where its middle is, and its size.
    let code = u32(s.soft + 0.5);
    let up = (f32((code >> 2u) & 127u) - 63.) / 63.;
    let cx = clamp(f32((code >> 9u) & 127u) / 126., 0.02, 0.98);
    let zoom = exp2((f32((code >> 16u) & 127u) - 63.) / 42.);
    var uv = (at - s.rect.xy) / size;
    var tall = s.power;
    var fade = 1.;
    // Those that stand on the ground, and those that hang from a line through the middle.
    let ground = (kind <= 1) || (kind == 11) || (kind == 12) || (kind == 15) || (kind == 19) || (kind == 31) || (kind == 33) || (kind == 35) || (kind == 50) || (kind == 51);
    let line = (kind == 6) || (kind == 10) || (kind == 13) || (kind == 14) || (kind == 16) || (kind == 17) || (kind == 18) || (kind == 28) || (kind == 47);
    if (ground) {
        uv.y += up * select(0.12, 0.7, up > 0.);
        tall *= 1. + 0.4 * min(up, 0.);
        // There's less room over it.
        tall *= 1. - 0.55 * max(up, 0.);
        let filled = (kind == 0) || (kind == 12) || (kind == 15) || (kind == 19);
        if (uv.y > 1. && !filled) {
            // Its reflection, as over water.
            fade = 0.42 * max(1. - (uv.y - 1.) * 1.6, 0.15);
            uv.y = 2. - uv.y;
        }
    } else if (line) {
        uv.y += up * 0.42;
        tall *= 1. - 0.75 * abs(up);
    }
    let p = s.rect.xy + uv * size;
    // The middle of those that have one.
    let hub = vec2f(cx, 0.5 - up * 0.45);
    // From it to the farthest corner, in heights of the place.
    let reach = length(vec2f(max(cx, 1. - cx) * size.x / size.y, 0.5 + abs(up) * 0.45));
    // How many times wider than usual it is.
    let long = max(size.x / size.y / 1.6, 1.);
    let t = s.radius.x;
    let beat = (s.radius.y % 256.) / 255.;
    // How much of it is here: it arrives with the music and leaves with it, each in its own way.
    let live = floor(s.radius.y / 256.) / 4095.;
    let last = smoothstep(0., 0.3, live);
    let aspect = size.x / size.y;
    let wide = aspect / zoom;
    let strength = s.color.a;
    var a = s.color.rgb;
    var b = s.color2.rgb;
    if ((code & 1u) != 0u) {
        a = hue(uv.x * 0.8 + t * 0.03);
        b = hue(uv.x * 0.8 + 0.35 + t * 0.03);
    }
    // The low notes in the middle, the high ones at both sides.
    // Round where both sides meet, or a point would show there.
    let side = sqrt(pow(off(uv.x, cx), 2.) + 0.004) - 0.0632;
    var col = vec3f(0.);
    var al = 0.;
    switch kind {
        case 0 { // Waves, the near ones over the far ones.
            for (var i = 0; i < 5; i++) {
                let k = f32(i) / 4.;
                let x = uv.x * wide;
                let loud = loud(s, side * 0.8 + k * 0.2);
                var y = sin(x * (2.1 + k * 1.3) + t * (0.35 + k * 0.32) + k * 4.) * 0.5
                    + sin(x * (4.7 - k * 1.1) - t * (0.27 + k * 0.2) + k * 9.) * 0.3
                    + sin(x * 8.3 + t * 0.8 + k * 17.) * 0.14 * loud;
                y = y * (0.035 + 0.1 * loud + 0.03 * beat) + loud * 0.18 * (1. - k * 0.55);
                // The far ones sink first.
                let here = stay(live, 1. - k, 0.6);
                let shown = smoothstep(0., 0.35, here);
                let top = 1. - tall * (0.9 - 0.62 * k) * (0.62 + y * 2.4) * here;
                let d = (uv.y - top) * size.y / px;
                let body = clamp(d + 0.5, 0., 1.);
                let crest = exp(-abs(d) * 0.5) * (0.35 + 0.65 * loud) * shown;
                let foam = exp(-max(d, 0.) / 46.) * 0.5;
                let c = mix(b, a, k);
                let w = body * (0.14 + 0.13 * k + foam * 0.5) * shown;
                col = mix(col, c, w);
                al = mix(al, 1., w);
                col += mix(c, vec3f(1.), 0.4) * crest * 0.55;
                al = min(1., al + crest * 0.55);
            }
            // Premultiplied by hand: what isn't covered stays clear.
            return vec4f(min(col, vec3f(1.)) * strength * fade, al * strength * fade);
        }
        case 1 { // Bars.
            let n = max(floor(size.x / (13. * px * zoom)), 6.);
            let r = min(size.x / n * 0.33, 4.2 * px * zoom);
            let cell = floor(uv.x * n);
            let mid = (cell + 0.5) / n;
            // They fall from the ends to the middle.
            let here = stay(live, off(mid, cx), 0.45);
            let v = pow(loud(s, off(mid, cx)), 1.25) * here;
            let h = max(v * tall * size.y, 3. * px);
            let q = vec2f((uv.x - mid) * size.x, size.y - (p.y - s.rect.y) - h * 0.5);
            let half = vec2f(r, h * 0.5);
            let d = sd_squircle(q, half, vec2f(r), 2.).x;
            let up = 1. - (p.y - (s.rect.w - h)) / h;
            col = mix(b, a, clamp(up, 0., 1.));
            al = (edge_aa(d) * (0.35 + 0.6 * clamp(up, 0., 1.)) + exp(-max(d, 0.) / (9. * px)) * 0.16 * v) * smoothstep(0., 0.2, here);
        }
        case 2 { // Rings that breathe.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q);
            let ang = atan2(q.y, q.x);
            // Those near this point of as many as there are up to the corners.
            let gap = 0.1033 * (0.6 + 0.6 * tall);
            let near = i32(round((r - 0.06) / gap - 1.));
            for (var j = near - 1; j <= near + 1; j++) {
                if (j < 0) { continue; }
                let k = f32(j) / 6.;
                let e = band(s, (j + 2) % 12);
                let wob = sin(ang * f32(3 + (j * 5) % 7) + t * (0.6 - 0.17 * f32(j % 7))) * 0.012 * e;
                // The last ones go out from the middle, as in water.
                let here = stay(live, 1. - f32(j) * gap * zoom / reach, 0.5);
                let rr = 0.06 + gap * f32(j + 1) + e * 0.04 + beat * 0.025 + wob + gap * 0.6 * (1. - here);
                let d = abs(r - rr) * size.y * zoom / px;
                let line = (exp(-d * 0.42) * (0.35 + e) + exp(-d * 0.045) * 0.22 * e) * here;
                col += mix(a, b, 0.5 - 0.5 * cos(k * 2.6)) * line;
                al += line;
            }
            col /= max(al, 1e-3);
        }
        case 3 { // Aurora.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let x = uv.x * wide * (1.1 + k * 0.5) + k * 3.7;
                let fold = sin(x * 1.7 + t * 0.21) + sin(x * 3.1 - t * 0.17 + k * 5.) * 0.5 + sin(x * 6.7 + t * 0.4) * 0.16;
                let base = 0.2 + tall * 0.5 + fold * 0.09 - k * 0.07 - up * 0.4 - 0.22 * (1. - live);
                let d = uv.y - base;
                let ray = 0.7 + 0.3 * sin(x * 38. + fold * 9. + t * 0.9);
                let e = loud(s, fract(x * 0.21 + k * 0.3));
                let up = exp(min(d, 0.) * (4.6 - 2.4 * e)) * smoothstep(0.05, -0.01, d);
                // Piece by piece, while it goes up.
                let w = up * ray * (0.2 + 0.46 * e) * stay(live, 0.5 + 0.5 * sin(x * 2.3 + k * 4.), 0.55);
                col += mix(a, b, clamp(-d * 2.4 + k * 0.3, 0., 1.)) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 4 { // Stars that drift and blink.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let cell = (36. + 40. * k) * px * mix(1., zoom, 0.7);
                let q = (p + vec2f(t * (4. + 13. * k), t * -3. * k) * px) / cell;
                let id = floor(q);
                let h = hash2(id + f32(i) * 31.);
                if (h > 0.62 + 0.36 * tall) { continue; }
                let at = vec2f(hash2(id + 7.1), hash2(id + 3.7)) * 0.7 + 0.15;
                let d = length(fract(q) - at) * cell / px;
                let blink = 0.55 + 0.45 * sin(t * (0.7 + h * 3.) + h * 40.);
                let e = band(s, i32(h * 11.99));
                let r = 0.75 + 1.1 * k + e * 1.3;
                // Its glow ends before the cell does.
                let u = abs(fract(q) - 0.5) * 2.;
                let edge = 1. - smoothstep(0.7, 1., max(u.x, u.y));
                let w = (smoothstep(r + 0.8, r - 0.4, d) + exp(-d / (2.5 + 4. * e)) * 0.5 * edge) * blink * (0.5 + 0.8 * e) * spark(stay(live, fract(h * 91.7), 0.25));
                col += mix(mix(a, b, h * 2.), vec3f(1.), 0.45) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 5 { // Liquid drops that join.
            let q = vec2f(uv.x * aspect, uv.y);
            var f = 0.;
            var tone = 0.;
            // Spread evenly, and more of them the longer the place is.
            let many = 8 + 3 * i32(clamp(long * 1.4 / zoom - 0.9, 0., 3.));
            for (var i = 0; i < many; i++) {
                let k = f32(i);
                let e = band(s, i % 12);
                let at = vec2f(
                    ((f32((i * 3) % many) + 0.5) / f32(many) + 0.6 / f32(many) * sin(t * (0.23 + k * 0.03) + k * 2.4)) * aspect,
                    0.5 + 0.46 * cos(t * (0.12 + k * 0.011) + k * 1.7));
                let r = (0.09 + 0.05 * sin(k * 5.)) * (0.6 + tall * 0.7) * (1. + e * 0.75) * zoom * sqrt(min(long, 4.))
                    * stay(live, fract(k * 0.618), 0.6);
                let g = r * r / max(dot(q - at, q - at), 1e-4);
                f += g;
                tone += g * k / f32(many - 1);
            }
            tone /= max(f, 1e-3);
            let w = smoothstep(0.92, 1.06, f);
            let rim = exp(-abs(f - 1.) * 7.) * 0.7;
            col = mix(a, b, tone) * (0.72 + 0.3 * smoothstep(1., 3.4, f)) + rim * 0.4;
            al = min(w * 0.62 + rim * 0.5, 1.) * smoothstep(0., 0.1, live);
        }
        case 6 { // Threads, as a scope of strings.
            for (var i = 0; i < 9; i++) {
                let k = f32(i) / 8.;
                let e = loud(s, k);
                let y = 0.5 + (k - 0.5) * 0.16 * tall
                    + sin(uv.x * wide * (3. + k * 7.) + t * (1.1 + k * 1.3) + k * 3.) * (0.03 + 0.3 * e) * tall * smoothstep(0.1, 0.9, live) * (0.7 + 0.3 * sin(uv.x * wide * 1.3 + k * 5. - t * 0.3));
                let d = abs(uv.y - y) * size.y / px;
                let w = (exp(-d * 0.75) * 0.75 + exp(-d * 0.09) * 0.13 * e) * inwards(off(uv.x, cx), stay(live, abs(k * 2. - 1.), 0.6));
                col += mix(a, b, k) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 7 { // A sun going down over a grid.
            let line = clamp(1. - tall * 0.52 - up * 0.3, 0.12, 0.95);
            if (uv.y < line) {
                let q = vec2f((uv.x - cx) * aspect, uv.y - line + 0.06 - 0.5 * (1. - live) * min(zoom, line * 3.));
                let r = 0.25 * min(zoom, line * 3.) + beat * 0.012;
                let d = (length(q) - r) * size.y;
                let cut = smoothstep(0.35, 0.65, abs(fract(uv.y * 30. - t * 0.12) - 0.5) * 2.) + smoothstep(line - 0.12, line - 0.3, uv.y);
                // The sun sets, and the hills last a little more.
                let ridge = (loud(s, side) * 0.16 * (0.4 + side) + 0.012) * last;
                let hill = smoothstep(0., 2. / size.y, uv.y - (line - ridge));
                let sun = edge_aa(d) * clamp(cut, 0., 1.);
                col = mix(b, a, clamp((line - uv.y) * 2.6, 0., 1.));
                al = max(sun * 0.95, exp(-max(d, 0.) / (90. * px)) * 0.22);
                col = mix(col, b * 0.32, hill);
                al = max(al * smoothstep(0., 0.5, live), hill * 0.9 * last);
            } else {
                let z = (uv.y - line) / (1. - line) + 0.015;
                let depth = 1. / z;
                let gx = abs(fract((uv.x - cx) * aspect * depth * 1.7) - 0.5);
                let gz = abs(fract(depth * 1.1 + t * 0.55) - 0.5);
                let wide = vec2f(depth * 1.7 * 1.4 / size.y, depth * depth * 1.1 * 1.4 / (size.y * (1. - line)));
                let g = max(smoothstep(0.5 - wide.x * px - 0.004, 0.5, gx), smoothstep(0.5 - wide.y * px - 0.004, 0.5, gz));
                col = mix(a, b, z);
                al = g * (0.25 + 0.6 * z + 0.3 * beat) + exp(-z * 14.) * 0.4;
                al *= stay(live, z, 0.6);
            }
        }
        case 8 { // Rain of light.
            for (var i = 0; i < 3; i++) {
                let k = f32(i) / 2.;
                let w = (26. - 9. * k) * px * zoom;
                let c = floor(p.x / w);
                let h = hash2(vec2f(c, f32(i)));
                if (h > 0.75 + 0.35 * tall) { continue; }
                let e = band(s, i32(fract(h * 5.) * 11.99));
                let y = fract(uv.y * 0.7 - t * (0.1 + 0.22 * h) - h * 9.);
                let trail = pow(y, 9. - 4. * e);
                let d = abs(fract(p.x / w) - 0.5) * w / px;
                let g = trail * exp(-d * (1.5 - 0.7 * k)) * (0.5 + 0.8 * e) * stay(live, fract(h * 13.7), 0.35);
                col += mix(b, mix(a, vec3f(1.), pow(y, 40.)), y) * g;
                al += g;
            }
            col /= max(al, 1e-3);
        }
        case 10 { // Rounded bars from the middle, as a voice message.
            let n = max(floor(size.x / (9. * px * zoom)), 6.);
            let r = min(size.x / n * 0.3, 2.3 * px * zoom);
            let mid = (floor(uv.x * n) + 0.5) / n;
            let far = off(mid, cx);
            let e = loud(s, far * 0.9);
            let here = stay(live, far, 0.45);
            let v = pow(e, 1.2) * (0.72 + 0.28 * sin(mid * 61. + t * 2.1)) * here;
            let h = max(v * tall * size.y * 0.5, r);
            let q = vec2f((uv.x - mid) * size.x, (uv.y - 0.5) * size.y);
            let half = vec2f(r, h);
            let d = sd_squircle(q, half, vec2f(r), 2.).x;
            col = mix(a, b, clamp(abs(q.y) / max(h, 1.), 0., 1.) * 0.55 + far * 0.45);
            // Dots at the end, which go too.
            al = (edge_aa(d) * 0.95 + exp(-max(d, 0.) / (7. * px)) * 0.2 * e) * smoothstep(0., 0.2, here);
        }
        case 11 { // Columns of lit dots, with the peak apart.
            let cell = vec2f(8. * px * zoom);
            let n = max(floor(size.x / cell.x), 6.);
            let rows = max(floor(size.y / cell.y), 3.);
            let g = vec2f(uv.x * n, (1. - uv.y) * rows);
            let id = floor(g);
            let mid = (id.x + 0.5) / n;
            let e = loud(s, off(mid, cx));
            let v = pow(e, 1.15) * (0.8 + 0.2 * sin(id.x * 2.7 + t * 1.4)) * tall * rows * stay(live, hash2(vec2f(id.x, 3.)), 0.6);
            let q = (fract(g) - 0.5) * vec2f(size.x / n, size.y / rows);
            let d = length(q) - min(2.5 * px * zoom, size.x / n * 0.36);
            let up = id.y / rows;
            let on = smoothstep(0.6, -0.2, id.y - v);
            let tip = smoothstep(0.75, 0.2, abs(id.y - floor(v + 1.6))) * step(0.06, e);
            col = mix(mix(b, a, clamp(up * 1.5, 0., 1.)), vec3f(1.), tip * 0.5);
            al = edge_aa(d) * max(0.07, max(on * (0.55 + 0.45 * up), tip * 0.9)) * stay(live, up * 0.6, 0.3);
        }
        case 12 { // Sharp peaks, one row in front of the other.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let n = (13. + 9. * k) * clamp(aspect * 0.55, 0.5, 4.) / zoom;
                let x = uv.x * n + k * 3.3 + t * (0.05 + 0.05 * k);
                let c = floor(x);
                let h0 = hash2(vec2f(c, k * 7.)) * 0.75 + 0.25;
                let h1 = hash2(vec2f(c + 1., k * 7.)) * 0.75 + 0.25;
                let m = mix(h0, h1, fract(x));
                let e = loud(s, side * 0.85 + k * 0.1);
                let here = stay(live, 1. - k, 0.6);
                let shown = smoothstep(0., 0.3, here);
                let v = m * (0.1 + e * 0.95) * (1.05 - 0.4 * k) * tall * here;
                let d = (uv.y - (1. - v)) * size.y / px;
                let w = clamp(d + 0.5, 0., 1.) * (0.3 + 0.18 * k) * shown;
                let ridge = exp(-abs(d) * 0.8) * 0.5 * shown;
                let c3 = mix(a, b, k);
                col = mix(col, c3, w) + mix(c3, vec3f(1.), 0.35) * ridge;
                al = min(1., mix(al, 1., w) + ridge);
            }
            return vec4f(min(col, vec3f(1.)) * strength * fade, al * strength * fade);
        }
        case 13 { // A line of current that jumps with the beat.
            for (var i = 0; i < 3; i++) {
                let k = f32(i) / 2.;
                let n = (34. + 26. * k) * clamp(aspect * 0.55, 0.4, 4.) / zoom;
                let x = uv.x * n;
                let c = floor(x);
                let tick = floor(t * (7. - 2. * k));
                let far = (0.62 + 0.38 * sin(uv.x * wide * 1.1 + t * 0.5 + k * 2.)) * smoothstep(0.2, 0.9, live);
                let e = loud(s, off((c + 0.5) / n, cx));
                let y0 = (hash2(vec2f(c, tick + k * 31.)) - 0.5) * select(-1., 1., i32(c) % 2 == 0);
                let y1 = (hash2(vec2f(c + 1., tick + k * 31.)) - 0.5) * select(-1., 1., i32(c + 1.) % 2 == 0);
                let y = 0.5 + mix(y0, y1, fract(x)) * (0.05 + 0.92 * e) * far * tall;
                let slope = (y1 - y0) * (0.05 + 0.92 * e) * far * tall * n / max(aspect, 0.01);
                let d = abs(uv.y - y) * size.y / px / sqrt(1. + slope * slope);
                let w = (exp(-d * 1.1) * 0.9 + exp(-d * 0.14) * 0.24 * (0.4 + e)) * (1. - 0.45 * k)
                    // To a point in the middle, as an old screen.
                    * inwards(off(uv.x, cx), live) * spark(last);
                col += mix(mix(a, b, k), vec3f(1.), exp(-d * 1.6) * 0.5) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 14 { // Silk: many fine threads that cross, open and close along the way.
            let x = uv.x * wide * 3.4;
            // They gather into one, that goes to the middle.
            let pin = (0.62 + 0.38 * sin(x * 0.55 + t * 0.21)) * smoothstep(0.15, 1., live);
            for (var i = 0; i < 26; i++) {
                let k = f32(i) / 25.;
                let f = k * 2. - 1.;
                let e = loud(s, abs(f) * 0.8);
                let y = 0.5 + pin * tall * (0.12 + 0.62 * e) * 0.62
                    * (sin(x * 1.35 + t * 0.55 + f * 1.5) * f + sin(x * 2.6 - t * 0.4 + f * 2.6) * 0.42 * (1. - 0.5 * abs(f)));
                let d = abs(uv.y - y) * size.y / px;
                let w = (exp(-d * 1.5) * 0.42 + exp(-d * 0.2) * 0.02) * inwards(off(uv.x, cx), smoothstep(0., 0.6, live));
                col += mix(a, b, k) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 15 { // Print dots that swell under a wave.
            let cell = 7. * px * zoom;
            let r45 = mat2x2f(0.7071, -0.7071, 0.7071, 0.7071);
            let q = r45 * (p - s.rect.xy) / cell;
            let mid = transpose(r45) * ((floor(q) + 0.5) * cell) / size;
            let far = off(mid.x, cx);
            let e = loud(s, far);
            let top = 1. - tall * (0.22 + 0.7 * e) - 0.05 * sin(mid.x * wide * 5. + t * 0.8);
            let r = clamp((mid.y - top) * 1.5 + 0.1, 0., 1.) * 0.62 * stay(live, 1. - mid.y + 0.25 * hash2(floor(q)), 0.5);
            let d = (length(fract(q) - 0.5) - r) * cell;
            col = mix(a, b, clamp((mid.y - top) * 1.2, 0., 1.));
            al = edge_aa(d) * step(0.02, r) * 0.85;
        }
        case 16 { // Pulse: thin bars that grow both ways from the middle line, with the beat.
            let n = max(floor(size.x / (7. * px * zoom)), 8.);
            let r = min(size.x / n * 0.3, 1.7 * px * zoom);
            let cell = floor(uv.x * n);
            let mid = (cell + 0.5) / n;
            let far = off(mid, cx);
            let e = loud(s, far * 0.9 + 0.05 * sin(cell * 1.7 + t * 3.));
            // The middle goes first, and the silence runs to the ends.
            let here = stay(live, 1. - far, 0.45);
            let h = max(pow(e, 1.1) * tall * size.y * (0.8 + 0.2 * beat) * here, 2. * r);
            let q = vec2f((uv.x - mid) * size.x, (uv.y - 0.5) * size.y);
            let half = vec2f(r, h * 0.5);
            let d = sd_squircle(q, half, vec2f(r), 2.).x;
            col = mix(a, b, far);
            al = (edge_aa(d) * 0.92 + exp(-max(d, 0.) / (6. * px)) * 0.22 * e) * smoothstep(0., 0.2, here);
        }
        case 17 { // Ribbon: one bright line that moves as the song does, and its two echoes.
            for (var i = 0; i < 3; i++) {
                let k = f32(i);
                let x = uv.x * wide * 2.4 - k * 0.35;
                let e = loud(s, side * 0.8 + k * 0.08);
                let y = 0.5 + tall * (sin(x * 2.2 + t * 1.9) * (0.08 + 0.26 * e) + sin(x * 5.3 - t * 2.7) * 0.1 * e)
                    * (1. + 0.12 * beat);
                let d = abs(uv.y - y) * size.y / px;
                // It slips away to one side, its echoes before it.
                let w = (exp(-d * d * 0.35) + exp(-d * 0.14) * 0.22 * e) * (1. - k * 0.34) * wipe(uv.x, stay(live, k * 0.5, 0.65));
                col += mix(a, b, k * 0.5) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 18 { // Heartbeat: a trace that jumps where the music does.
            let x = uv.x * wide * 1.6 - t * 0.9;
            let beatAt = fract(x);
            let e = loud(s, fract(floor(x) * 0.37 + 0.1));
            let spike = exp(-pow((beatAt - 0.5) * 24., 2.)) - 0.45 * exp(-pow((beatAt - 0.56) * 26., 2.))
                - 0.25 * exp(-pow((beatAt - 0.44) * 26., 2.));
            let jump = smoothstep(0.35, 0.9, live);
            let y = 0.55 - tall * jump * spike * (0.15 + 0.4 * e + 0.12 * beat);
            let slope = 1. + abs(spike) * 9. * tall * jump;
            let d = abs(uv.y - y) * size.y / px / slope;
            // Flat, and then the trace ends.
            al = (exp(-d * d * 0.5) + exp(-d * 0.2) * 0.18) * wipe(uv.x, smoothstep(0., 0.6, live));
            col = mix(a, b, uv.x);
        }
        case 19 { // Relief: ridges one in front of the other, each a line over what it hides.
            let n = clamp(floor(size.y / (15. * px * zoom)), 5., 15.);
            var seen = 1.;
            for (var i = 0; i < 15; i++) {
                if (f32(i) >= n || seen < 0.02) { break; }
                let k = f32(i) / (n - 1.);
                let e = loud(s, fract(side * 0.7 + k * 0.45));
                let x = uv.x * wide * 5.5 + k * 13.;
                let m = noise2(vec2f(x + t * 0.35, k * 9. + t * 0.12)) * 0.62 + noise2(vec2f(x * 2.7 - t * 0.5, k * 5.)) * 0.38;
                let base = 1.02 - k * tall * 0.86;
                let here = stay(live, k, 0.5);
                let y = base - m * m * (0.05 + 0.42 * e + 0.05 * beat) * tall * here;
                let d = (uv.y - y) * size.y / px;
                let c = mix(a, b, k);
                let under = clamp(d + 0.5, 0., 1.) * here;
                let w = (exp(-abs(d) * 0.7) * (0.6 + 0.5 * e) * here + under * (0.05 + exp(-max(d, 0.) / 11.) * (0.12 + 0.3 * e))) * seen;
                col += c * w;
                al += w;
                // What it hides.
                seen *= 1. - 0.9 * under;
            }
            col /= max(al, 1e-3);
        }
        case 20 { // Honeycomb whose cells light up.
            let cell = 25. * px * zoom;
            let r = vec2f(1., 1.7320508);
            let q = (at - s.rect.xy - size * 0.5) / cell;
            let q1 = q - r * round(q / r);
            let q2 = q - r * 0.5 - r * round((q - r * 0.5) / r);
            let g = select(q2, q1, dot(q1, q1) < dot(q2, q2));
            let id = q - g;
            let d = (max(abs(g.x), dot(abs(g), vec2f(0.5, 0.8660254))) - 0.44) * cell;
            let mid = id * cell / size + 0.5;
            let e = loud(s, off(clamp(mid.x, 0., 1.), cx));
            let m = noise2(id * 0.32 + vec2f(t * 0.35, -t * 0.22));
            let v = smoothstep(0.95 - tall, 1.3 - tall * 0.8, m * 0.75 + e * 0.75 + beat * 0.08);
            col = mix(mix(b, a, m), vec3f(1.), v * v * 0.28);
            al = (edge_aa(d) * (0.055 + 0.82 * v) + exp(-abs(d) / (1.6 * px)) * (0.06 + 0.3 * v))
                * spark(stay(live, hash2(round(id * vec2f(2., 1.1547005)) + 0.5), 0.25));
        }
        case 21 { // Rays from a point to every edge.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y);
            let far = length(q);
            let turn = atan2(q.x, q.y) / 6.2831853 + 0.5;
            let n = floor(76. / zoom);
            let c = floor(turn * n);
            let e = loud(s, abs((c + 0.5) / n * 2. - 1.));
            let grow = 0.1 + tall * (0.1 + 1.1 * e + 0.12 * beat) * reach;
            let wedge = abs(fract(turn * n) - 0.5) * 6.2831853 * far / n * size.y / px;
            let half = 6.2831853 * far / n * 0.27 * size.y / px;
            let ray = clamp(half - wedge + 0.5, 0., 1.) * smoothstep(0.055, 0.075, far);
            let on = smoothstep(grow + 0.02, grow - 0.2 * reach, far);
            col = mix(a, b, clamp(far / grow, 0., 1.));
            // Back to the point they came from.
            al = ray * (0.24 + 0.7 * on) * inwards(far / reach, stay(live, 0.4 * hash2(vec2f(c, 5.)), 0.7))
                + exp(-abs(far - 0.055 - 0.012 * beat) * size.y / px * 0.5) * 0.7 * last;
        }
        case 22 { // A tunnel one flies through.
            let q = vec2f((uv.x - hub.x) * mix(aspect, 1., 0.35), uv.y - hub.y);
            let m = pow(pow(abs(q.x), 4.) + pow(abs(q.y), 4.), 0.25) + 1e-4;
            let z = log2(m) * 2.6 / zoom - t * 0.75;
            let id = floor(z);
            let e = band(s, i32(abs(id)) % 12);
            let d = abs(fract(z) - 0.5) * m * size.y / px * 0.27 * zoom;
            let near = smoothstep(0.015, 0.4, m);
            let spoke = abs(fract(atan2(q.y, q.x) / 6.2831853 * 16. + 0.5) - 0.5) * m * size.y / px * 0.4;
            col = mix(a, b, 0.5 + 0.5 * sin(id * 1.3));
            al = (exp(-d * 0.75) * (0.45 + 0.6 * e) + exp(-d * 0.09) * 0.38 * e + exp(-spoke) * 0.24) * near * (0.45 + 0.7 * tall) * inwards(length(q) / reach, live)
                // Its end is the last thing to be seen.
                + exp(-m * 16.) * (0.25 + 0.5 * beat + 0.7 * (1. - live)) * last;
        }
        case 23 { // A sea of dots seen from above its shore.
            let line = clamp(0.92 - tall * 0.8 - up * 0.3, 0.04, 0.9);
            for (var i = 0; i < 22; i++) {
                let k = (f32(i) + fract(t * 0.7)) / 22.;
                let row = f32(i) - floor(t * 0.7);
                let near = 1. / (1. + (1. - k) * 7.);
                let base = line + (1.04 - line) * (near - 0.125) / 0.875;
                let gap = 0.115 * near * zoom;
                let u = (uv.x - cx) * aspect / gap;
                let c = round(u);
                let e = loud(s, off(clamp(cx + c * gap / aspect, 0., 1.), cx));
                let wave = sin(c * 0.42 + row * 0.5 + t * 0.6) * 0.5 + sin(c * 0.17 - row * 0.33) * 0.5;
                let y = base - (0.5 + 0.5 * wave) * (0.07 + 0.34 * e) * near * tall * live;
                let d = length(vec2f((u - c) * gap, uv.y - y)) * size.y / px;
                let r = clamp(0.012 * near * zoom * size.y / px, 0.6, 5.) * (1. + 0.6 * e);
                let w = (smoothstep(r + 0.7, r - 0.5, d) + exp(-d / (r * 1.6)) * 0.25 * e) * smoothstep(0., 0.2, k) * stay(live, 1. - k, 0.4);
                col += mix(b, mix(a, vec3f(1.), 0.4 * e), 0.5 + 0.5 * wave) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 24 { // Marble: veins that flow and bend.
            let q = vec2f(uv.x * aspect, uv.y) * 2.1 / zoom;
            let w = vec2f(cloud(q + vec2f(t * 0.05, 3.)), cloud(q * 1.1 + vec2f(5., -t * 0.06)));
            let n = cloud(q * 0.7 + w * 1.5 + t * 0.02);
            let e = loud(s, clamp(n * 1.5 - 0.25, 0., 1.));
            let v = abs(fract(n * 6. - t * 0.12) - 0.5) * 2.;
            let vein = pow(v, 14. - 9. * e) ;
            col = mix(mix(a, b, smoothstep(0.3, 0.7, n)), vec3f(1.), vein * 0.35);
            // The stone goes dark first, then its veins.
            al = (0.14 * live + 0.3 * e * v * live + vein * (0.4 + 0.6 * e)) * (0.35 + 0.75 * tall) * stay(live, n * 1.7 - 0.35, 0.45);
        }
        case 25 { // Cut glass: each piece with its own light.
            let q = (at - s.rect.xy) / (60. * px * zoom);
            let c = floor(q);
            var d1 = 9.;
            var d2 = 9.;
            var id = vec2f(0.);
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let g = c + vec2f(f32(x), f32(y));
                    let h = hash2(g);
                    let o = g + 0.5 + 0.36 * vec2f(sin(t * 0.4 + h * 40.), cos(t * 0.33 + h * 23.));
                    let d = length(q - o);
                    if (d < d1) { d2 = d1; d1 = d; id = g; } else if (d < d2) { d2 = d; }
                }
            }
            let h = hash2(id + 3.);
            let e = band(s, i32(h * 11.99));
            // Each piece gets smaller and goes.
            let here = stay(live, hash2(id + 21.), 0.45);
            let edge = (d2 - d1) * 30. * zoom - 16. * zoom * (1. - here);
            let shine = 0.5 + 0.5 * sin(dot(q - id, vec2f(1.7, 2.3)) + h * 9. + t * 0.5);
            col = mix(mix(a, b, hash2(id + 11.)), vec3f(1.), 0.3 * shine * e + 0.5 * exp(-abs(edge) * 0.7));
            al = (0.14 + (0.3 + 0.9 * tall) * e * (0.6 + 0.4 * shine)) * smoothstep(0.4, 1.6, edge) + exp(-abs(edge) * 0.6) * (0.3 + 0.3 * e);
            al *= smoothstep(0., 0.4, here);
        }
        case 26 { // A curtain of light with its folds.
            for (var i = 0; i < 3; i++) {
                let k = f32(i) / 2.;
                let x = uv.x * wide * (5. + 4. * k) + sin(uv.y * 2.2 + t * 0.5 + k * 3.) * 0.35 + k * 5. + t * (0.12 - 0.2 * k);
                let c = floor(x);
                let e = band(s, i32(hash2(vec2f(c, k * 3.)) * 11.99));
                let fold = pow(0.5 - 0.5 * cos(fract(x) * 6.2831853), 1.6);
                let low = smoothstep(1.25, 0.1, uv.y / max(0.3 + tall * (0.7 + 0.5 * e), 0.1));
                let w = (0.1 + fold * (0.18 + 0.75 * e)) * low * (0.75 - 0.2 * k)
                    // Opened to both sides, one behind the other.
                    * wipe(off(uv.x, cx), stay(live, 1. - k, 0.7));
                col += mix(mix(a, b, k), vec3f(1.), fold * e * 0.3) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 27 { // A pond: rings that cross each other.
            let q = vec2f(uv.x * aspect, uv.y);
            var v = 0.;
            for (var i = 0; i < 5; i++) {
                let k = f32(i);
                let e = band(s, i * 2 + 1);
                let o = vec2f((fract(k * 0.4) + 0.1 + 0.07 * sin(k * 2.4 + t * 0.09)) * aspect, 0.5 + 0.45 * cos(k * 1.9 + t * 0.07));
                let d = length(q - o);
                v += sin(d * 34. / zoom - t * 2.6 + k) * (0.12 + e) * exp(-d * 0.9 / long) * stay(live, k * 0.25, 0.6);
            }
            let crest = smoothstep(0.15, 1.05, v);
            let dip = smoothstep(-0.1, -1., v);
            col = mix(mix(b, a, clamp(v * 0.5 + 0.5, 0., 1.)), vec3f(1.), crest * 0.35);
            al = (0.1 * live + crest * 0.75 + dip * 0.22) * (0.4 + 0.7 * tall) * last;
        }
        case 28 { // Two strands that turn around each other.
            let x = uv.x * wide * 4.2 + t * 0.9;
            let e = loud(s, side);
            // Both become one, that goes to the middle.
            let amp = tall * (0.17 + 0.27 * e + 0.04 * beat) * smoothstep(0.25, 1., live);
            let part = 0.5236;
            let c = (floor(x / part) + 0.5) * part;
            let rung = abs(x - c) / (wide * 4.2) * size.x / px;
            let y = sin(x) * amp;
            let slope = sqrt(1. + pow(cos(x) * amp * 4.2 / zoom, 2.));
            for (var i = 0; i < 2; i++) {
                let turn = select(-1., 1., i == 0);
                let near = 0.5 + 0.5 * cos(x) * turn;
                let d = abs(uv.y - 0.5 - y * turn) * size.y / px / slope;
                let r = (1.2 + 2.2 * near) * min(size.y / px / 150., 1.6);
                let ball = length(vec2f(rung, (uv.y - 0.5 - sin(c) * amp * turn) * size.y / px));
                let w = smoothstep(r + 0.8, r - 0.4, d) * (0.45 + 0.55 * near) + exp(-d / 9.) * 0.2 * e
                    + smoothstep(r * 2. + 0.8, r * 2. - 0.4, ball);
                col += mix(mix(a, b, f32(i)), vec3f(1.), 0.35 * near) * w;
                al += w;
            }
            let link = smoothstep(1.3, 0.4, rung) * step(abs(uv.y - 0.5), abs(sin(c)) * amp) * (0.25 + 0.45 * e);
            col = (col + mix(a, b, 0.5) * link) / max(al + link, 1e-3);
            al = (al + link) * inwards(off(uv.x, cx), smoothstep(0., 0.6, live));
        }
        case 29 { // Bubbles going up.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let cell = (44. + 46. * k) * px * zoom;
                let q0 = (at - s.rect.xy) / cell;
                let c = floor(q0.x + k * 0.5);
                let h0 = hash2(vec2f(c, f32(i) * 17.));
                let q = vec2f(q0.x + k * 0.5, q0.y + t * (0.25 + 0.45 * h0) + h0 * 9.);
                let id = floor(q);
                let h = hash2(id + f32(i) * 5.);
                if (h > 0.3 + 0.65 * tall) { continue; }
                // It swells and bursts.
                let here = stay(live, fract(h * 43.), 0.2);
                let e = band(s, i32(fract(h * 7.) * 11.99));
                let r = (0.14 + 0.14 * fract(h * 13.)) * (0.75 + 0.75 * e) * (1.18 - 0.18 * here);
                let o = vec2f(0.5 + 0.12 * sin(t * 1.3 + h * 30.), 0.5);
                let g = fract(q) - o;
                let d = (length(g) - r) * cell / px;
                let rim = exp(-abs(d) * 0.75) * 0.75;
                let body = clamp(0.5 - d, 0., 1.) * (0.08 + 0.3 * e * smoothstep(-r, r, g.y));
                let spot = exp(-length(g + r * vec2f(0.38, 0.42)) * cell / px * 0.42) * 0.8;
                let w = (rim + body * here + spot) * here;
                col += mix(mix(a, b, fract(h * 3.)), vec3f(1.), spot * 0.7) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 30 { // Mosaic: tiles that light up in waves.
            let n = max(round(size / (24. * px * zoom)), vec2f(1.));
            let g = uv * n;
            let id = floor(g);
            let cell = size / n;
            // They turn over one after the other, from corner to corner.
            let here = stay(live, 1. - dot((id + 0.5) / n, vec2f(0.5)), 0.35);
            let half = max((cell * 0.5 - 1.6 * px) * vec2f(here, 1.), vec2f(0.01));
            let d = sd_squircle((fract(g) - 0.5) * cell, half, vec2f(min(half.x, half.y) * 0.45), 2.).x;
            let mid = (id + 0.5) / n;
            let e = loud(s, off(mid.x, cx));
            let m = 0.5 + 0.5 * sin(id.x * 0.45 + id.y * 0.62 - t * 1.7 + hash2(id) * 1.6);
            let v = pow(m, 2.2) * (0.25 + 1.1 * e) * (0.35 + tall) + beat * 0.06;
            col = mix(mix(b, a, m), vec3f(1.), clamp(v - 0.45, 0., 0.45));
            al = edge_aa(d) * (0.05 + 0.85 * clamp(v + 0.6 * here * (1. - here), 0., 1.)) * smoothstep(0., 0.12, here);
        }
        case 31 { // Flames.
            let y = 1. - uv.y;
            let e = loud(s, side);
            let x = uv.x * wide * 3.6;
            let n = cloud(vec2f(x + sin(y * 5. + t) * 0.12, y * 3.2 / max(tall, 0.2) - t * 1.5)) * 0.72 + noise2(vec2f(x * 2.6, y * 5. - t * 2.4)) * 0.28;
            // The fire gets low, and what is left are its embers.
            let fire = max(tall * (0.42 + 0.75 * e + 0.08 * beat) * (0.12 + 0.88 * smoothstep(0.15, 1., live)), 0.01);
            let v = n * 1.25 + 0.2 - y / fire - 0.9 * (1. - smoothstep(0., 0.3, live));
            let core = smoothstep(0.28, 0.95, v);
            col = mix(mix(b, a, smoothstep(0.05, 0.5, v)), vec3f(1.), core * 0.55);
            al = smoothstep(0., 0.3, v) * 0.9 * smoothstep(0., 0.1, live);
            let dying = 4. * live * (1. - live);
            if (dying > 0.) {
                let g = vec2f(uv.x * size.x / px + 7. * sin(y * 9. + t * 1.7), y * size.y / px - t * 46.) / (21. * zoom);
                let h = hash2(floor(g));
                let far1 = length(fract(g) - 0.25 - 0.5 * vec2f(h, fract(h * 17.))) * 21. * zoom;
                let ember = step(h, 0.4) * (exp(-far1 * far1 * 0.16) + 0.4 * exp(-far1 * 0.35)) * smoothstep(tall * 1.1 + 0.1, 0., y) * min(dying * 1.6, 1.) * (0.6 + 0.4 * sin(t * 9. + h * 50.));
                let coal = exp(-y * size.y / px * 0.14) * dying * (0.35 + 0.65 * noise2(vec2f(x * 7., t * 1.4)));
                col = mix(col, mix(a, vec3f(1.), 0.5 * ember), clamp((ember + coal) * 1.4, 0., 1.));
                al = max(al, min(ember * 1.3 + coal * 0.8, 1.));
            }
        }
        case 32 { // A nebula, with its stars.
            let q = vec2f(uv.x * aspect, uv.y) * 1.7 / zoom;
            let w = cloud(q + vec2f(t * 0.04, -t * 0.03));
            let n = cloud(q * 1.3 + w * 1.7 - t * 0.03);
            let e = loud(s, clamp(w * 1.4 - 0.2, 0., 1.));
            // It comes apart, and its stars go one by one.
            let g = smoothstep(0.62 - 0.4 * tall, 1., n + 0.3 * e - 0.85 * (1. - live));
            let c = (at - s.rect.xy) / (31. * px);
            let h = hash2(floor(c) + 4.);
            let d = length(fract(c) - 0.2 - 0.6 * vec2f(h, fract(h * 17.))) * 31.;
            let glint = step(h, 0.4) * exp(-d * 1.1) * (0.5 + 0.5 * sin(t * (1. + 4. * h) + h * 50.)) * (0.6 + e)
                * spark(stay(live, 0.7 * fract(h * 31.), 0.25));
            col = mix(mix(a, b, smoothstep(0.35, 0.65, w)), vec3f(1.), clamp(glint + g * g * 0.25, 0., 0.9));
            al = 0.1 * live + g * 0.8 + glint;
        }
        case 33 { // A city at night whose towers are the music.
            for (var i = 0; i < 3; i++) {
                let k = f32(i) / 2.;
                let n = max(round(size.x / ((30. + 20. * k) * px * zoom)), 5.);
                let c = floor(uv.x * n);
                let h = hash2(vec2f(c, 3. + f32(i) * 9.));
                let e = loud(s, off((c + 0.5) / n, cx));
                // First its windows go dark, then the towers are gone.
                let v = tall * (0.14 + 0.3 * h + (0.62 - 0.2 * k) * e) * (1.1 - 0.35 * k) * smoothstep(0., 0.5, live);
                let y = 1. - uv.y;
                let d = (y - v) * size.y / px;
                let body = clamp(0.5 - d, 0., 1.);
                let g = vec2f(fract(uv.x * n) * (2. + floor(h * 3.)), (v - y) * size.y / (9. * px * zoom));
                let pane = step(0.28, fract(g.x)) * step(fract(g.x), 0.74) * step(0.3, fract(g.y)) * step(fract(g.y), 0.72);
                let lamp = hash2(floor(g) + vec2f(c * 7., f32(i)));
                let on = pane * step(1. - 0.25 - 0.5 * e, lamp) * step(1., g.y) * stay(live, 0.4 + 0.6 * fract(lamp * 57.), 0.06);
                let c3 = mix(b, a, k);
                let w = body * (0.3 + 0.14 * k) * last;
                col = mix(col, c3 * (0.5 + 0.4 * clamp(1. + d / 90., 0., 1.)), w);
                al = mix(al, 1., w);
                let lit = body * on * (0.4 + 0.5 * k) + exp(-abs(d) * 0.9) * 0.6 * last;
                col += mix(c3, vec3f(1.), 0.55) * lit * 0.8;
                al = min(1., al + lit * 0.6);
            }
            return vec4f(min(col, vec3f(1.)) * strength * fade, al * strength * fade);
        }
        case 34 { // A galaxy that turns.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q) + 1e-3;
            // Its heart takes it all in, faster and faster.
            let fall = 1. - live;
            let turn = atan2(q.y, q.x) + fall * fall * 2.4;
            let e = loud(s, clamp(r * 0.9, 0., 1.));
            let arm = 0.5 + 0.5 * cos(turn * 3. - log(r) * 5.2 - t * 0.55);
            let dust = cloud(q * 6. + 20.);
            let v = pow(arm, 2.6) * (0.35 + 0.65 * dust);
            let g = (at - s.rect.xy) / (13. * px);
            let h = hash2(floor(g));
            let star = step(fract(h * 7.), 0.3 + 0.4 * arm) * exp(-length(fract(g) - 0.2 - 0.6 * vec2f(h, fract(h * 29.))) * 13. * 0.8) * (0.4 + e);
            let heart = exp(-r * (15. - 5. * beat + 9. * fall)) * (1. + fall) * last;
            col = mix(mix(a, b, clamp(r * 1.3, 0., 1.)), vec3f(1.), clamp(star * 0.7 + heart, 0., 0.9));
            al = (v * (0.22 + 0.9 * e) * (0.3 + tall) + star * 0.8) * inwards(r * zoom / reach, live) + heart;
        }
        case 35 { // A keyboard: what sounds lights its key.
            let n = max(floor(size.x / (27. * px * zoom)), 7.);
            let high = min(0.3 * size.y, 74. * px * zoom) / size.y;
            let y = 1. - uv.y;
            let c = floor(uv.x * n);
            // Each note, from its loudness and its own turn to play.
            let e = loud(s, off((c + 0.5) / n, cx));
            let turn = 0.5 + 0.5 * sin(c * 2.4 + t * 1.6 + 3. * sin(c * 1.3 - t * 0.5));
            // One last run over all the keys, and each goes with its note.
            let here = stay(live, 1. - (c + 0.5) / n, 0.3);
            let v = max(smoothstep(0.3, 0.85, e * (0.45 + 0.8 * turn) + 0.12 * beat), min(4.4 * here * (1. - here), 1.));
            let u = fract(uv.x * n);
            let cell = size.x / n / px;
            if (y < high) {
                let gap = smoothstep(0.2, 1.2, min(u, 1. - u) * cell);
                let b1 = i32(c) % 7;
                // The black ones, between two white ones.
                let left = (b1 != 0) && (b1 != 3);
                let right = (b1 != 2) && (b1 != 6);
                let dark = select(0., 1., y > high * 0.4 && ((left && u < 0.29) || (right && u > 0.71)));
                col = mix(mix(vec3f(1.), a, 0.25 + 0.75 * v), b * 0.12, dark);
                al = gap * (0.5 + 0.45 * v);
                al = mix(al, 0.92, dark);
            } else {
                let far = (y - high) / max(tall * (0.35 + 0.65 * e), 0.02);
                let beam = exp(-far * 2.6) * (1. - pow(abs(u - 0.5) * 2., 4.));
                col = mix(mix(a, b, clamp(far, 0., 1.)), vec3f(1.), exp(-far * 14.) * 0.5);
                al = beam * (0.06 + 0.9 * v);
            }
            al *= smoothstep(0., 0.5, here);
        }
        case 36 { // Two shores: waves from above and from below.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let low = uv.y > 0.5;
                let side_t = select(-1., 1., low);
                let x = uv.x * wide * (2. + k * 1.6);
                let e = loud(s, side * 0.8 + k * 0.15);
                let m = sin(x + t * (0.5 + 0.3 * k) * side_t + k * 3. + select(2.1, 0., low)) * 0.5 + sin(x * 2.3 - t * 0.6 + k * 7.) * 0.25;
                let here = stay(live, 1. - k, 0.6);
                let shown = smoothstep(0., 0.3, here);
                let v = tall * (0.5 - 0.09 * k) * (0.3 + 0.55 * e + 0.05 * beat + m * (0.12 + 0.2 * e)) * here;
                let d = (min(uv.y, 1. - uv.y) - v) * size.y / px;
                let w = clamp(0.5 - d, 0., 1.) * 0.22 * shown;
                let crest = exp(-abs(d) * 0.55) * (0.3 + 0.6 * e) * shown;
                let c3 = mix(select(b, a, low), select(a, b, low), k);
                col = mix(col, c3, w) + mix(c3, vec3f(1.), 0.4) * crest * 0.55;
                al = min(1., mix(al, 1., w) + crest * 0.55);
            }
            return vec4f(min(col, vec3f(1.)) * strength, al * strength);
        }
        case 37 { // Arrows that run from the middle to both ends.
            let x = abs(uv.x - cx) * aspect;
            let z = (x + abs(uv.y - 0.5) * 0.75) * 4.6 / zoom - t * 0.8;
            let id = floor(z);
            let e = loud(s, off(uv.x, cx));
            let h = hash2(vec2f(id, 5.));
            let thick = 0.1 + tall * (0.1 + 0.3 * e * (0.6 + 0.4 * h));
            let d = (abs(fract(z) - 0.5) - thick) / 4.6 * zoom * size.y / px;
            col = mix(a, b, h);
            // The last ones run out by both ends.
            al = (clamp(0.5 - d, 0., 1.) * (0.12 + 0.72 * e) + exp(-abs(d) * 0.6) * (0.12 + 0.35 * e)) * wipe(off(uv.x, cx), live);
        }
        case 38 { // Orbits, each with what goes around it.
            let q = vec2f((uv.x - hub.x) * aspect, (uv.y - hub.y) * 1.25) / zoom;
            let r = length(q);
            let turn = atan2(q.y, q.x) / 6.2831853;
            for (var i = 0; i < 11; i++) {
                let k = f32(i) / 10.;
                let e = band(s, i);
                // They fall into the sun, the far ones first.
                let here = stay(live, k, 0.6);
                let rr = (0.1 + (reach / zoom * 0.95 - 0.1) * pow(k, 1.25) * (0.85 + 0.2 * tall) + 0.012 * beat) * mix(0.1, 1., here);
                let d = abs(r - rr) * size.y * zoom / px;
                let ahead = fract(turn * select(-1., 1., i % 2 == 0) - t * (0.11 - 0.06 * k) - f32(i) * 0.37);
                let tail = pow(1. - ahead, 5. - 2.5 * e);
                let ball = length(vec2f(min(ahead, 1. - ahead) * 6.2831853 * rr, r - rr)) * size.y * zoom / px;
                let big = (2.6 + 3.4 * e) * mix(0.8, 1.3, k);
                let w = (exp(-d * 0.8) * (0.2 + 0.85 * tail * (0.35 + e)) + exp(-d * 0.12) * 0.25 * tail * e
                    + smoothstep(big + 0.8, big - 0.5, ball) + exp(-ball / (big * 1.6)) * 0.4 * e) * smoothstep(0., 0.35, here);
                col += mix(mix(a, b, k), vec3f(1.), 0.4 * smoothstep(big + 2., 0., ball)) * w;
                al += w;
            }
            let sun = exp(-r * (26. - 9. * beat)) * (1. + 0.8 * (1. - live)) * last;
            col = mix(col / max(al, 1e-3), vec3f(1.), clamp(sun, 0., 0.7));
            al += sun;
        }
        case 39 { // Waves over still water, and what the water gives back of them.
            let shore = clamp(0.62 - up * 0.3, 0.3, 0.92);
            let wet = uv.y > shore;
            let depth = max(uv.y - shore, 0.);
            let x = uv.x * wide + select(0., sin(uv.y * 80. - t * 2.4) * (0.012 + 0.08 * depth), wet);
            let h = abs(uv.y - shore) * select(1., 1.6, wet);
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let e = loud(s, side * 0.8 + k * 0.2);
                let m = sin(x * (1.9 + k * 1.5) + t * (0.45 + 0.3 * k) + k * 4.) * 0.55 + sin(x * (4.6 - k) - t * 0.38 + k * 7.) * 0.3;
                let v = shore * tall * max(0.3 + 0.55 * e - 0.1 * k + m * (0.16 + 0.3 * e) + 0.05 * beat, 0.03) * stay(live, 1. - k, 0.6);
                let d = (h - v) * size.y / px;
                let w = clamp(0.5 - d, 0., 1.) * (0.12 + 0.1 * k);
                let crest = exp(-abs(d) * 0.55) * (0.35 + 0.6 * e);
                let c3 = mix(a, b, k);
                col = mix(col, c3, w) + mix(c3, vec3f(1.), 0.4) * crest * 0.55;
                al = min(1., mix(al, 1., w) + crest * 0.55);
            }
            // The water is still, and its line goes to the middle.
            let give = select(1., 0.6 * exp(-depth * 1.8), wet) * last;
            let shine = exp(-abs(uv.y - shore) * size.y / px * 0.6) * (0.3 + 0.3 * beat) * inwards(off(uv.x, cx), smoothstep(0., 0.7, live));
            col = min(col, vec3f(1.)) * give + mix(b, vec3f(1.), 0.5) * shine;
            al = min(1., al * give + shine);
            return vec4f(min(col, vec3f(1.)) * strength, al * strength);
        }
        case 40 { // A map of heights: lines that never cross, over a land that moves.
            let e = loud(s, side);
            let q = vec2f((uv.x - cx) * aspect, uv.y - 0.5) / zoom * 1.7;
            let step1 = 0.012;
            var f = vec3f(0.);
            for (var i = 0; i < 3; i++) {
                let o = q + vec2f(f32(i == 1), f32(i == 2)) * step1;
                f[i] = noise2(o + vec2f(t * 0.05 + 30., t * 0.07)) + noise2(o * 2.1 - vec2f(t * 0.09, 4.)) * (0.2 + 0.22 * e);
            }
            let lines = 8. + 7. * tall;
            let z = f.x * lines;
            let steep = max(length(f.yz - f.xx) / step1 * lines * 1.7 / zoom, 0.6);
            let d = (0.5 - abs(fract(z) - 0.5)) / steep * size.y / px;
            let main = select(0.55, 1., i32(round(z)) % 4 == 0);
            let line1 = exp(-d * d * 0.55) * main + exp(-d * 0.3) * 0.2 * e;
            col = mix(mix(b, a, clamp(f.x * 0.9, 0., 1.)), vec3f(1.), 0.3 * line1 * main);
            // The water covers it from the valleys to the tops.
            al = (line1 * (0.45 + 0.7 * e) + clamp(f.x - 0.35, 0., 1.) * (0.12 + 0.3 * e)) * stay(live, 1. - (f.x - 0.2) / 0.9, 0.3);
        }
        case 41 { // Strings held at both ends, each trembling with its note.
            for (var i = 0; i < 7; i++) {
                let k = f32(i) / 6.;
                let e = band(s, i * 11 / 6);
                let y0 = 0.5 + (k - 0.5) * (0.35 + 0.5 * tall);
                let held = sqrt(max(sin(3.14159 * uv.x), 0.));
                let amp = tall * (0.015 + 0.13 * e + 0.02 * beat) * held * smoothstep(0.2, 0.9, live);
                let shape1 = sin(uv.x * wide * (4. + k * 5.) + k * 2.) * amp;
                let y = y0 + shape1 * sin(t * (5. + k * 3.) + k * 9.);
                let d = abs(uv.y - y) * size.y / px;
                let blur = clamp((abs(shape1) - abs(uv.y - y0)) * size.y / px + 0.5, 0., 1.);
                // Let go by one end and by the other, in turns.
                let w = (exp(-d * 0.8) * (0.55 + 0.5 * e) + exp(-d * 0.13) * 0.2 * e + blur * 0.13)
                    * wipe(select(uv.x, 1. - uv.x, i % 2 == 0), stay(live, k, 0.55));
                col += mix(mix(a, b, k), vec3f(1.), 0.3 * exp(-d * 0.8)) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 42 { // A ribbon tied in loops that turn without end.
            let x = clamp((uv.x - 0.5) / 0.485, -0.9999, 0.9999);
            let turn = acos(x);
            // Whole, for both ends to close.
            let loops = clamp(round(wide * 1.9), 2., 24.);
            let e = loud(s, side);
            for (var i = 0; i < 6; i++) {
                let strand = f32(i / 2);
                let way = select(-1., 1., i % 2 == 0);
                let g = turn * loops * way + t * 0.6 + strand * 0.75;
                let amp = tall * (0.24 + 0.2 * e + 0.03 * beat) * (1. - 0.1 * strand) * smoothstep(0.1, 1., live);
                let slope = min(sqrt(1. + pow(cos(g) * loops * amp / sqrt(1. - x * x) / 0.485 / aspect, 2.)), 14.);
                let d = abs(uv.y - 0.5 - sin(g) * amp) * size.y / px / slope;
                let near = 0.5 + 0.5 * cos(g);
                let w = (exp(-d * d * 0.4) * (0.45 + 0.55 * near) + exp(-d * 0.14) * 0.2 * e) * (1. - 0.28 * strand)
                    * smoothstep(0.498, 0.455, abs(uv.x - 0.5)) * inwards(abs(uv.x * 2. - 1.), stay(live, strand * 0.5, 0.7));
                col += mix(mix(a, b, clamp(uv.x * 0.6 + strand * 0.25, 0., 1.)), vec3f(1.), 0.35 * near * exp(-d)) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 43 { // Bars and their echoes, each row farther than the one before.
            let foot = 0.97 - up * 0.35;
            for (var i = 5; i >= 0; i--) {
                let k = f32(i) / 5.;
                let near = 1. - 0.42 * k;
                let cell = 15. * px * zoom * near;
                let x = (uv.x - cx) * size.x / cell;
                let c = floor(x);
                let mid = cx + (c + 0.5) * cell / size.x / near;
                let e = loud(s, clamp(off(mid, cx), 0., 1.) * 0.9);
                let wave1 = 0.78 + 0.22 * sin(c * 1.7 + t * 2.2 - k * 5.);
                let floor1 = foot - 0.3 * tall * k;
                let here = stay(live, k, 0.5);
                let v = max(tall * 0.62 * pow(e, 1.15) * wave1 * near, 3. * px / size.y) * here;
                let over = (floor1 - uv.y) * size.y / px;
                let top = (floor1 - v - uv.y) * size.y / px;
                let edge = (0.5 - abs(fract(x) - 0.5)) * cell / px;
                let body = smoothstep(1., 2., edge) * clamp(over + 0.5, 0., 1.) * clamp(0.5 - top, 0., 1.);
                let cap = body * exp(-abs(top) * 0.45);
                let light = near * near;
                let c3 = mix(mix(a, b, clamp(-top * px / size.y / max(v, 0.01), 0., 1.)), vec3f(1.), cap * 0.5);
                let w = body * (0.35 + 0.55 * light) * smoothstep(0., 0.2, here);
                col = mix(col, c3 * (0.35 + 0.65 * light), w);
                al = mix(al, 1., w);
            }
            let glow = exp(-abs(uv.y - foot) * 30.) * 0.12 * last;
            col += a * glow;
            al = min(1., al + glow);
            return vec4f(min(col, vec3f(1.)) * strength, al * strength);
        }
        case 44 { // The moon behind clouds that pass.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q);
            let e = loud(s, side);
            let big = 0.2 + 0.05 * tall;
            let disc = edge_aa((r - big) * size.y * zoom);
            // It wanes to a thin crescent, with a trace of the dark side.
            let dark = 1. - edge_aa((length(q - vec2f(big * 2.3 * live, 0.)) - big) * size.y * zoom);
            let lit1 = disc * mix(0.1 * live, 1., dark) * smoothstep(0., 0.14, live);
            let halo = exp(-max(r - big, 0.) * (6.5 - 2.5 * beat)) * 0.55 * smoothstep(0., 0.8, live) * (1. - disc * (1. - dark));
            let sea = cloud(q * 8. + 40.);
            var sky = vec2f(uv.x * aspect, uv.y * 2.3) / zoom;
            sky += 0.5 * vec2f(noise2(sky * 1.3 + 5.), noise2(sky * 1.3 + 17.));
            let mist = cloud(sky * 1.5 + vec2f(t * 0.07 + 11., 3.)) * 0.7 + cloud(sky * 3.1 + vec2f(t * 0.12, 8.)) * 0.3;
            let veil = smoothstep(0.4, 0.78, mist + 0.2 * (uv.y - 0.5) + 0.06 * e);
            let g = (at - s.rect.xy) / (17. * px);
            let h = hash2(floor(g));
            let star = step(h, 0.22) * exp(-length(fract(g) - 0.2 - 0.6 * vec2f(fract(h * 13.), fract(h * 29.))) * 13.)
                * (0.5 + 0.5 * sin(t * (0.8 + h * 6.) + h * 60.)) * (1. - disc) * spark(stay(live, 0.75 * fract(h * 41.), 0.25));
            let moon = mix(mix(a, vec3f(1.), 0.72), a * 0.75, smoothstep(0.45, 0.75, sea) * 0.55);
            col = mix(mix(b, a, 0.35), moon, disc);
            let bare = max(lit1 * 0.97, halo + star * 0.9);
            col = mix(col, vec3f(1.), star * 0.6);
            // The clouds shine where the moon is behind them.
            let lit = mix(b * 0.75, mix(a, vec3f(1.), 0.35), clamp(halo * 1.5 + 0.35 * e, 0., 1.));
            let cover = veil * (0.3 + 0.35 * tall + 0.2 * e) * smoothstep(0.1, 0.9, live);
            col = mix(col, lit, cover);
            al = mix(bare, 0.95, cover);
        }
        case 45 { // Falling stars, all the same way.
            let g0 = (at - s.rect.xy) / (15. * px);
            let h0 = hash2(floor(g0));
            let star = step(h0, 0.25) * exp(-length(fract(g0) - 0.2 - 0.6 * vec2f(fract(h0 * 13.), fract(h0 * 29.))) * 12.)
                * (0.55 + 0.45 * sin(t * (0.8 + h0 * 6.) + h0 * 60.)) * spark(stay(live, 0.8 * fract(h0 * 41.), 0.2));
            // The sky they fall through, so that there's something between one and the next.
            let sky = 0.18 * live + live * 0.26 * cloud(vec2f(uv.x * aspect, uv.y) * 1.6 / zoom + vec2f(t * 0.04, 5.)) * (0.6 + 0.8 * loud(s, side));
            col = mix(a, vec3f(1.), 0.5) * star + mix(b, a, uv.x) * sky;
            al = star + sky;
            let along = (p.x * 0.88 + p.y * 0.47) / px;
            let across = (p.y * 0.88 - p.x * 0.47) / px;
            for (var i = 0; i < 3; i++) {
                let k = f32(i) / 2.;
                let lane = (34. - 10. * k) * zoom;
                let c = floor(across / lane);
                let h = hash2(vec2f(c, f32(i) + 3.));
                if (h > 0.6 + 0.4 * tall) { continue; }
                let e = band(s, i32(fract(h * 7.) * 11.99));
                let far = (300. + 260. * fract(h * 17.)) * zoom;
                let y = fract(along / far - t * (0.16 + 0.24 * fract(h * 5.)) - h * 9.);
                let d = abs(fract(across / lane) - 0.5) * lane;
                let tail = pow(y, 8. - 4. * e) * exp(-d * (1.7 - 0.6 * k)) * (0.35 + 0.8 * e);
                let head = exp(-length(vec2f((1. - y) * far, d)) * 0.42) * (0.6 + 0.6 * e);
                let w = (tail + head) * stay(live, fract(h * 29.), 0.35);
                col += mix(mix(b, a, y), vec3f(1.), clamp(pow(y, 30.) * 0.8, 0., 1.)) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 46 { // A spider's web that trembles outwards.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q);
            let n = 16.;
            let turn = (atan2(q.y, q.x) / 6.2831853 + 0.5) * n + sin(t * 0.13) * 0.6;
            let u = fract(turn) - 0.5;
            let far = clamp(r * zoom / reach, 0., 1.);
            let e = loud(s, far);
            // Each thread hangs a little between two spokes.
            let z = r * (1. + 0.22 * (0.25 - u * u)) * (13. - 4. * tall);
            let ring = floor(z);
            let pass1 = pow(0.5 + 0.5 * sin(ring * 0.85 - t * 2.6), 3.);
            let d = (0.5 - abs(fract(z + 0.06 * e * sin(t * 5. + ring * 2.)) - 0.5)) / (13. - 4. * tall) * zoom * size.y / px;
            let spoke = (0.5 - abs(u)) * 6.2831853 / n * r * zoom * size.y / px;
            let thread = exp(-d * 0.9) * (0.28 + 0.85 * e * (0.4 + pass1)) + exp(-d * 0.16) * 0.3 * e * pass1;
            let bone = exp(-spoke * 0.9) * (0.3 + 0.3 * e);
            let knot = exp(-(d * d + spoke * spoke) * 0.05) * (0.25 + 0.9 * e * pass1);
            col = mix(mix(a, b, far), vec3f(1.), clamp(knot, 0., 0.8));
            // Undone from the outside to its middle.
            al = (thread + bone + knot) * inwards(far, live);
        }
        case 47 { // Lightning from side to side.
            let tick = t * 2.4;
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let e = band(s, i * 3 + 1);
                let step1 = floor(tick + k * 0.77);
                let part = fract(tick + k * 0.77);
                var y = vec2f(0.);
                for (var j = 0; j < 2; j++) {
                    let x = (uv.x + f32(j) * 0.0025) * wide;
                    let old = noise2(vec2f(x * 5. + k * 9., step1 * 1.7)) * 0.55 + noise2(vec2f(x * 15., step1 * 2.9 + k * 5.)) * 0.28 + noise2(vec2f(x * 42., step1 * 4.1 + k)) * 0.12;
                    let next = noise2(vec2f(x * 5. + k * 9., step1 * 1.7 + 1.7)) * 0.55 + noise2(vec2f(x * 15., step1 * 2.9 + 2.9 + k * 5.)) * 0.28 + noise2(vec2f(x * 42., step1 * 4.1 + 4.1 + k)) * 0.12;
                    y[j] = mix(old, next, smoothstep(0.55, 1., part)) - 0.475;
                }
                let amp = tall * (0.55 + 0.7 * e);
                let slope = (y.y - y.x) * amp * size.y / (0.0025 * size.x);
                let line1 = 0.5 + (k - 0.5) * 0.36 * tall + y.x * amp;
                let d = abs(uv.y - line1) * size.y / px / sqrt(1. + slope * slope);
                // One last flash each.
                let flash = (0.35 + 0.65 * pow(1. - part, 1.6)) * spark(stay(live, k, 0.35));
                let w = exp(-d * 0.75) * (0.45 + 0.75 * e) * flash + exp(-d * 0.085) * (0.08 + 0.42 * e) * flash;
                col += mix(mix(a, b, k), vec3f(1.), 0.75 * exp(-d * 0.6)) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 48 { // Points that hold on to those near them.
            let cell = 58. * px * zoom;
            let g = (at - s.rect.xy) / cell;
            let c = floor(g);
            var spot: array<vec2f, 9>;
            var lit: array<f32, 9>;
            for (var i = 0; i < 9; i++) {
                let o = vec2f(f32(i % 3) - 1., f32(i / 3) - 1.);
                let h = hash2(c + o);
                let h2 = fract(h * 37.);
                spot[i] = o + 0.5 + 0.36 * vec2f(sin(t * (0.3 + 0.5 * h) + h * 40.), cos(t * (0.3 + 0.5 * h2) + h2 * 40.));
                let e = band(s, i32(h * 11.99));
                lit[i] = e * (0.65 + 0.35 * sin(t * 2. + h2 * 20.));
            }
            let f = g - c;
            for (var i = 0; i < 12; i++) {
                // From the middle one to the rest, and across the corners.
                var m = 4;
                var o = i + i / 4;
                if (i >= 8) {
                    m = array<i32, 4>(1, 3, 5, 7)[i - 8];
                    o = array<i32, 4>(3, 7, 1, 5)[i - 8];
                } else {
                    o = array<i32, 8>(0, 1, 2, 3, 5, 6, 7, 8)[i];
                }
                let v = spot[o] - spot[m];
                let k = clamp(dot(f - spot[m], v) / dot(v, v), 0., 1.);
                let d = length(f - spot[m] - v * k) * cell / px;
                let near = smoothstep(1.85, 0.7, length(v));
                let e = (lit[m] + lit[o]) * 0.5;
                let w = (exp(-d * 0.95) + exp(-d * 0.1) * 0.12) * near * (0.34 + (0.5 + 0.7 * tall) * e)
                    * smoothstep(0.35, 0.95, live);
                col += mix(a, b, clamp(uv.x + 0.4 * (k - 0.5), 0., 1.)) * w;
                al += w;
            }
            for (var i = 0; i < 9; i++) {
                let d = length(f - spot[i]) * cell / px;
                let big = 1.6 + 4. * lit[i] * (0.4 + tall);
                // They let go of each other, and then each goes out.
                let own = hash2(c + vec2f(f32(i % 3) - 1., f32(i / 3) - 1.) + 60.);
                let w = (smoothstep(big + 0.7, big - 0.7, d) + exp(-d / (big * 2.2)) * 0.5 * lit[i]) * spark(stay(live, 0.7 * own, 0.25));
                col += mix(mix(a, b, uv.x), vec3f(1.), 0.55) * w;
                al += w;
            }
            col /= max(al, 1e-3);
        }
        case 49 { // Bars around a circle.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q);
            let turn = fract(atan2(q.y, q.x) / 6.2831853 + 0.25);
            let n = 72.;
            let c = floor(turn * n);
            let mid = (c + 0.5) / n;
            let e = loud(s, 1. - abs(mid - 0.5) * 2.);
            let r0 = 0.17 + 0.02 * beat;
            // They go as the hand of a clock passes over them.
            let here = stay(live, 1. - mid, 0.3);
            let long1 = (0.03 + tall * 0.55 * pow(e, 1.2)) * (0.85 + 0.15 * sin(c * 2.4 + t * 2.)) * here;
            let across = abs(fract(turn * n) - 0.5) / n * 6.2831853 * r * zoom * size.y / px;
            let half1 = 0.33 / n * 6.2831853 * r * zoom * size.y / px;
            let ends = max(r0 - r, r - r0 - long1) * zoom * size.y / px;
            let bar = clamp(0.5 - ends, 0., 1.) * clamp(half1 - across + 0.5, 0., 1.);
            let ring = exp(-abs(r - r0 + 0.022) * zoom * size.y / px * 0.7) * 0.8 * smoothstep(0., 0.6, here);
            let k = clamp((r - r0) / max(tall * 0.5, 0.05), 0., 1.);
            // Rings of light that go out from it, as far as the corners.
            let out1 = r * zoom / reach;
            let echo1 = pow(0.5 + 0.5 * cos((out1 * 5. - t * 0.35) * 6.2831853), 10.) * (0.07 + 0.35 * loud(s, clamp(out1, 0., 1.))) * smoothstep(r0, r0 + 0.2, r);
            let core = smoothstep(r0 - 0.03, 0., r) * (0.12 + 0.4 * beat);
            col = mix(mix(a, b, k), vec3f(1.), 0.35 * ring);
            al = max(bar * (0.6 + 0.4 * e) * smoothstep(0., 0.15, here), max(ring, max(core, echo1) * live));
        }
        case 50 { // The lights of an equalizer, with the highest one held for a moment.
            let n = max(floor(size.x / (24. * px * zoom)), 6.);
            let cw = size.x / n;
            let ch = 8. * px * zoom;
            let c = floor(uv.x * n);
            let mid = (c + 0.5) / n;
            let here = stay(live, off(mid, cx), 0.5);
            let e = loud(s, off(mid, cx)) * (0.86 + 0.14 * sin(c * 1.9 + t * 2.3)) * here;
            let y = (1. - uv.y) * size.y / ch;
            let rows = max(floor(size.y / ch * tall), 3.);
            let row1 = floor(y);
            let top = floor(rows * clamp(e * 1.12 + 0.06 * beat, 0., 1.));
            let hold = min(top + floor(here * (2.6 + 1.4 * sin(t * 1.3 + c * 0.7))), rows);
            let u = (vec2f(fract(uv.x * n), fract(y)) - 0.5) * vec2f(cw, ch);
            let o = abs(u) - vec2f(cw * 0.4, ch * 0.32) + 1.6 * px;
            let d = (length(max(o, vec2f(0.))) + min(max(o.x, o.y), 0.) - 1.6 * px) / px;
            let box1 = clamp(0.5 - d, 0., 1.) * step(row1, rows - 0.5);
            let k = row1 / rows;
            let on = step(row1, top - 0.5);
            let held = 1. - step(0.5, abs(row1 - hold));
            col = mix(mix(a, b, k), vec3f(1.), 0.25 * on + 0.45 * held);
            al = box1 * max(max(on * 0.88, held * 0.95), 0.09) * smoothstep(0., 0.3, here) + exp(-max(d, 0.) * 0.4) * on * 0.12;
        }
        case 51 { // Blocks that pile up, and those still falling.
            let n = max(floor(size.x / (30. * px * zoom)), 5.);
            let cell = size.x / n;
            let c = floor(uv.x * n);
            let mid = (c + 0.5) / n;
            let e = loud(s, off(mid, cx));
            let h = hash2(vec2f(c, 9.));
            let room = size.y / cell;
            let y = (1. - uv.y) * room;
            let here = stay(live, fract(h * 13.), 0.6);
            let pile = room * tall * clamp(0.12 + 0.85 * e + 0.05 * beat, 0., 1.) * here;
            let row1 = floor(y);
            let high = clamp(pile - row1, 0., 1.);
            // A block grows from its middle as the music reaches it.
            let u = (vec2f(fract(uv.x * n), fract(y)) - 0.5) * cell / px;
            let half1 = cell / px * 0.45 * smoothstep(0., 0.7, high);
            let o = abs(u) - half1 + 4.;
            let d = length(max(o, vec2f(0.))) + min(max(o.x, o.y), 0.) - 4.;
            let own = hash2(vec2f(c * 1.7, row1 + 3.));
            var w = clamp(0.5 - d, 0., 1.) * step(4., half1);
            col = mix(mix(a, b, clamp(row1 / max(room * tall, 1.) * 0.7 + own * 0.35, 0., 1.)), vec3f(1.), smoothstep(-5., 0., d) * 0.32);
            al = w * (0.5 + 0.35 * own + 0.15 * e);
            let run = fract(t * (0.09 + 0.1 * h) + h * 7.);
            let fall = mix(room + 1., pile, run * run);
            let v = (vec2f(fract(uv.x * n) - 0.5, y - fall - 0.5)) * cell / px;
            let o2 = abs(v) - cell / px * 0.45 + 4.;
            let d2 = length(max(o2, vec2f(0.))) + min(max(o2.x, o2.y), 0.) - 4.;
            w = clamp(0.5 - d2, 0., 1.) * (0.25 + 0.55 * run) * smoothstep(0., 0.6, here);
            col = mix(col, mix(b, vec3f(1.), 0.25), w * step(pile, y));
            al = max(al, w);
        }
        case 52 { // Snow, near and far.
            for (var i = 0; i < 4; i++) {
                let k = f32(i) / 3.;
                let cell = mix(24., 74., k) * px * zoom;
                var g = (at - s.rect.xy) / cell;
                g.y -= t * mix(0.3, 0.55, k);
                g.x += 0.35 * sin(t * 0.4 + g.y * 0.7 + k * 4.) + t * 0.05;
                let c = floor(g);
                let h = hash2(c + f32(i) * 31.);
                let h2 = fract(h * 57.);
                let e = band(s, i32(h2 * 11.99));
                if (h > 0.45 + 0.5 * tall) { continue; }
                let d = length(fract(g) - 0.3 - 0.4 * vec2f(h2, fract(h * 91.))) * cell / px;
                let big = mix(1.2, 5.5, k) * zoom * (0.7 + 0.5 * h2 + 0.6 * e);
                let soft = mix(0.7, 3.2, k);
                let w = (smoothstep(big + soft, big - soft, d) * mix(0.5, 0.75, k) * (0.45 + 0.75 * e) + exp(-d / (big * 1.7)) * 0.35 * e)
                    * stay(live, fract(h * 71.), 0.4);
                col += mix(mix(b, a, h2), vec3f(1.), 0.6) * w;
                al += w;
            }
            // What has fallen melts.
            let lay = exp(-(1. - uv.y) * size.y / px * 0.05 / max(live, 0.05)) * (0.12 + 0.2 * beat) * last;
            col = (col + mix(a, vec3f(1.), 0.4) * lay) / max(al + lay, 1e-3);
            al += lay;
        }
        case 53 { // Fireworks.
            for (var i = 0; i < 7; i++) {
                let k = f32(i);
                let clock = t * (0.3 + 0.05 * fract(k * 0.37)) + k * 0.39;
                let turn = floor(clock);
                let age = fract(clock);
                let h = hash2(vec2f(k, turn));
                let h2 = hash2(vec2f(turn + 7., k));
                // They take turns along the whole width.
                let mid = vec2f((k + 0.15 + 0.7 * h) / 7., 0.16 + 0.5 * h2);
                let q = (uv - mid) * vec2f(aspect, 1.) / zoom;
                let e = band(s, i32(h2 * 11.99));
                let size1 = (0.16 + 0.34 * tall) * (0.6 + 0.7 * e);
                let open = 1. - pow(1. - clamp((age - 0.18) / 0.6, 0., 1.), 3.);
                let fade1 = smoothstep(1., 0.5, age);
                let fall = vec2f(q.x, q.y - 0.12 * open * age);
                let r = length(fall);
                let n = 18.;
                let ang = (atan2(fall.y, fall.x) / 6.2831853 + 0.5) * n + h * n;
                let own = hash2(vec2f(floor(ang), k + turn));
                let tip = size1 * open * (0.72 + 0.28 * own);
                let across = abs(fract(ang) - 0.5) / n * 6.2831853 * r * size.y * zoom / px;
                let back = (tip - r) / max(size1 * 0.45, 0.01);
                let tail = select(0., pow(clamp(1. - back, 0., 1.), 2.), back >= 0.) * exp(-across * 0.8);
                let head = exp(-length(vec2f((r - tip) * size.y * zoom / px, across)) * 0.55);
                let burst = step(0.18, age) * fade1 * (tail * 0.75 + head * 1.1 + exp(-r / max(size1, 0.01) * 5.) * (1. - open) * 1.4);
                // What goes up before it opens.
                let rise = clamp(age / 0.18, 0., 1.);
                let up1 = vec2f(uv.x - mid.x, uv.y - mix(1.05, mid.y, 1. - pow(1. - rise, 2.))) * vec2f(size.x, size.y) / px;
                let rocket = step(age, 0.18) * exp(-abs(up1.x) * 0.9) * select(0., exp(-up1.y * 0.045), up1.y >= 0.) * 0.8;
                // The last ones burn while no more go up.
                let w = burst * (0.55 + 0.6 * e) * stay(live, 0.6 * fract(k * 0.618), 0.4) + rocket * smoothstep(0.7, 1., live);
                col += mix(mix(a, b, fract(h * 5.)), vec3f(1.), clamp(0.6 * head + 0.3 * rocket, 0., 1.)) * w;
                al += w;
            }
            let g = (at - s.rect.xy) / (17. * px);
            let h = hash2(floor(g));
            let star = step(h, 0.34) * exp(-length(fract(g) - 0.2 - 0.6 * vec2f(fract(h * 13.), fract(h * 29.))) * 13.) * 0.6 * spark(stay(live, 0.8 * fract(h * 41.), 0.2));
            col = (col + vec3f(star)) / max(al + star, 1e-3);
            al += star;
        }
        case 54 { // An eclipse: the light of the sun around a dark moon.
            let q = vec2f((uv.x - hub.x) * aspect, uv.y - hub.y) / zoom;
            let r = length(q);
            let ang = atan2(q.y, q.x);
            let way = vec2f(cos(ang), sin(ang));
            let big = 0.17 + 0.05 * tall;
            let e = loud(s, 1. - abs(ang) / 3.14159);
            // Long rays of light, each as far as its note takes it.
            let rays = cloud(way * 2.6 + vec2f(t * 0.05 + 20., 7.)) * 0.6 + cloud(way * 7. - vec2f(t * 0.08, 31.)) * 0.4;
            let far = max(r - big, 0.);
            // The crown draws back, and a last bead shines before the dark.
            let bye = 1. - live;
            let crown = last * exp(-far * (1. + 5. * bye) * (11. - 7. * tall * (0.4 + e)) / (0.35 + 1.1 * rays)) * (0.5 + 0.5 * e + 0.2 * beat);
            let line1 = exp(-abs(r - big) * size.y * zoom / px * 0.35) * smoothstep(0.1, 0.6, live);
            // The last light, that goes around it.
            let bead = vec2f(cos(t * 0.21 - 0.8), sin(t * 0.21 - 0.8)) * big;
            let gem = exp(-length(q - bead) * (26. - 9. * beat - 9. * bye * last)) * (1.1 + 0.7 * bye) * smoothstep(0., 0.2, live);
            let disc0 = edge_aa((r - big) * size.y * zoom);
            let disc = disc0 * last;
            let g = (at - s.rect.xy) / (17. * px);
            let h = hash2(floor(g));
            let star = step(h, 0.24) * exp(-length(fract(g) - 0.2 - 0.6 * vec2f(fract(h * 13.), fract(h * 29.))) * 13.)
                * (0.5 + 0.5 * sin(t * (0.8 + h * 6.) + h * 60.)) * (1. - disc) * spark(stay(live, 0.75 * fract(h * 41.), 0.25));
            let haze = live * 0.24 * cloud(vec2f(uv.x * aspect, uv.y) * 2.2 / zoom + vec2f(t * 0.05 + 9., 2.)) * (0.6 + 0.8 * loud(s, side));
            let light = crown * (1. - disc0) + line1 + gem;
            col = mix(mix(b, a, clamp(crown * 1.3, 0., 1.)), vec3f(1.), clamp(line1 * 0.7 + gem * 0.9 + star, 0., 1.));
            al = max(light, max(star * 0.9, haze));
            col = mix(col, mix(b * 0.05, vec3f(1.), clamp(gem * 0.8 + line1 * 0.6, 0., 1.)), disc0);
            al = max(al, disc * 0.9);
        }
        default { // Clouds of color.
            let q = vec2f(uv.x * aspect / long, uv.y);
            var w = 0.;
            let c = mix(a, b, 0.5).gbr;
            for (var i = 0; i < 6; i++) {
                let k = f32(i);
                let at = vec2f(((fract(k * 0.5) * 0.9 + k * 0.09 + 0.05) + 0.16 * sin(t * 0.17 + k * 1.9)) * aspect / long, 0.5 + 0.55 * cos(t * 0.09 + k * 2.6));
                let e = band(s, i * 2);
                let g = exp(-dot(q - at, q - at) * (3.4 - 1.2 * e) / (zoom * zoom) / mix(0.25, 1., live)) * (0.7 + 0.6 * e) * stay(live, k * 0.2, 0.6);
                col += array<vec3f,3>(a, b, mix(a, c, 0.35))[i % 3] * g;
                w += g;
            }
            col /= max(w, 1e-3);
            // The colors shrink and go one by one.
            al = (0.4 * live + 0.6 * min(w, 1.)) * (0.35 + 0.6 * tall);
        }
    }
    let noise = (fract(52.982 * fract(dot(p, vec2f(0.06711056, 0.00583715)))) - 0.5) / 255.;
    al = clamp(al, 0., 1.) * strength * fade;
    return vec4f(clamp(col + noise, vec3f(0.), vec3f(1.)) * al, al);
}

@fragment
fn fs_scene(in: VOut) -> @location(0) vec4f {
    let s = shapes[in.i];
    let p = in.p;
    return scene(s, p) * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
}
