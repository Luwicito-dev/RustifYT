// Everything that is not glass: fills, strokes, shadows, text, icons, images.

struct Shape {
    rect: vec4f,
    uv: vec4f,          // texture coords, or gradient direction in xy
    color: vec4f,
    color2: vec4f,
    radius: vec2f,
    stroke: f32,
    soft: f32,
    clip: vec4f,
    kind: u32,
    mask: u32,
    power: f32,
    pad: f32,
};

@group(0) @binding(3) var<storage, read> shapes: array<Shape>;
@group(1) @binding(0) var glyphs: texture_2d<f32>;
@group(1) @binding(1) var sprites: texture_2d<f32>;
@group(2) @binding(0) var image: texture_2d<f32>;

const RRECT: u32 = 0u;
const GLYPH: u32 = 1u;
const SPRITE: u32 = 2u;
const IMAGE: u32 = 3u;
const ARC: u32 = 4u;
const LINE: u32 = 5u;
// The inside of glass drawn at half resolution: premultiplied, scaled up.
const HALF: u32 = 6u;
const NV12: u32 = 7u;
const WAVES: u32 = 8u;
// 9 is a scene: each has a pipeline of its own, in `scene.wgsl`.
const FLOW: u32 = 10u;
const SPIN: u32 = 11u;

// Same palette and resting curves as the software wallpaper. Only the
// wave geometry and the position of the highlights change over time.
fn waves(uv: vec2f, dark: f32, m: vec4f, pixel: vec2f) -> vec3f {
    let a = mix(vec3f(228,246,255), vec3f(11,22,51), dark);
    let b = mix(vec3f(202,192,255), vec3f(33,24,88), dark);
    let c = mix(vec3f(100,155,255), vec3f(24,77,157), dark);
    let d = mix(vec3f(236,255,255), vec3f(113,217,255), dark);
    let e = mix(vec3f(131,117,248), vec3f(117,93,250), dark);
    let f = mix(vec3f(190,234,255), vec3f(8,15,40), dark);
    let x = uv.x - 0.5;
    let t = vec4f(0,1,2,3);
    let glow = (uv - vec2f(0.12 + 0.065*m.y, 0.52 + 0.045*m.w)) * vec2f(3., 2.44949);
    var col = mix(mix(a, b, dot(uv,vec2f(0.68,0.32))), c, exp(-dot(glow,glow))*0.9);
    let bend = sin(x*4.6 + t*1.6 + m*0.25);
    let v = uv.y - (0.34 + 0.15*t + bend*(0.13 + 0.012*m.wxyz)
        - x*(0.16 + t*0.04) + 0.013*m.zwxy);
    let light = 0.5 + 0.5*cos(x*6.0 + t*2.0 + m.yzwx*0.56);
    let shine = light*light;
    let edge = array<vec3f,4>(d,d,e,d);
    let base = array<vec3f,4>(c,e,f,c);
    let rim = exp(-abs(v)*45.) * (0.08 + 0.32*shine);
    let silk = exp(-max(v,vec4f(0.))*9.) * (0.12 + 0.5*shine);
    let cover = clamp(v*G.size.y + 0.5, vec4f(0.), vec4f(1.)) * (0.26 + 0.15*t);
    for (var i = 0; i < 4; i++) {
        col = mix(col, mix(base[i], edge[i], silk[i]), cover[i]);
        col = mix(col, edge[i], rim[i]);
    }
    // Screen-space dither keeps long gradients smooth without temporal noise.
    let noise = fract(52.982 * fract(dot(pixel, vec2f(0.06711056, 0.00583715)))) - 0.5;
    return (col + noise) / 255.;
}

// ----- Living backdrops -----
// Everything here depends only on the shape: its colors, its clock and the
// twelve bands of the music packed three to a number.

// The cover melted into itself: two turned copies, bent by slow waves.
fn flow(s: Shape, p: vec2f) -> vec3f {
    let size = max(s.rect.zw - s.rect.xy, vec2f(1.));
    let q = (p - (s.rect.xy + s.rect.zw) * 0.5) / max(size.x, size.y);
    let t = s.radius.x;
    var sum = vec3f(0.);
    for (var i = 0; i < 2; i++) {
        let k = f32(i);
        let a = t * (0.055 - 0.093 * k) + k * 2.2 + length(q) * (1.4 - k);
        var r = mat2x2f(cos(a), -sin(a), sin(a), cos(a)) * q * (0.72 + 0.16 * sin(t * 0.07 + k));
        r += vec2f(sin(q.y * 5. + t * 0.23 + k * 2.), cos(q.x * 4. - t * 0.19)) * 0.07 * s.radius.y;
        // Mirrored at its borders, so it never ends.
        let m = abs(fract((r + 0.5) * 0.5) * 2. - 1.);
        sum += textureSampleLevel(image, samp, m * 0.94 + 0.03, 1.).rgb;
    }
    let c = sum * 0.5;
    let gray = dot(c, vec3f(0.299, 0.587, 0.114));
    let noise = (fract(52.982 * fract(dot(p, vec2f(0.06711056, 0.00583715)))) - 0.5) / 255.;
    return clamp(mix(vec3f(gray), c, 1.3) + noise, vec3f(0.), vec3f(1.));
}

struct VOut {
    @builtin(position) pos: vec4f,
    @location(0) p: vec2f,
    @location(1) t: vec2f,
    @location(2) @interpolate(flat) i: u32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let s = shapes[ii];
    let c = quad_corner(vi);
    var lo = s.rect.xy;
    var hi = s.rect.zw;
    if (s.kind == LINE) {
        let r = s.stroke + 1.0;
        lo = min(s.rect.xy, s.rect.zw) - r;
        hi = max(s.rect.xy, s.rect.zw) + r;
    } else if (s.kind == RRECT || s.kind == ARC) {
        let e = s.soft * 2.5 + 1.0;
        lo -= e;
        hi += e;
    }
    var o: VOut;
    o.p = mix(lo, hi, c);
    o.t = mix(s.uv.xy, s.uv.zw, c);
    o.pos = to_ndc(o.p);
    o.i = ii;
    return o;
}

fn chroma(x: i32, y: i32) -> vec2f {
    return vec2f(textureLoad(image, vec2i(x * 2, y), 0).r, textureLoad(image, vec2i(x * 2 + 1, y), 0).r);
}
@fragment
fn fs(in: VOut) -> @location(0) vec4f {
    let s = shapes[in.i];
    let p = in.p;
    var cov = 1.0;
    var color = s.color;
    let center = (s.rect.xy + s.rect.zw) * 0.5;
    let half = (s.rect.zw - s.rect.xy) * 0.5;

    if (s.kind == WAVES) {
        let rgb = waves(in.t, s.color.r, s.color2, p);
        return vec4f(rgb, 1.) * s.color.a * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == FLOW) {
        return vec4f(flow(s, p) * s.color.rgb, 1.) * s.color.a * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == SPIN) {
        let q = p - center;
        let a = s.radius.x;
        let r = mat2x2f(cos(a), -sin(a), sin(a), cos(a)) * q / max(half * 2., vec2f(1.));
        // Computed by hand: the turn has no part in how small the picture is.
        let lod = max(log2(max(f32(textureDimensions(image).x) / max(half.x * 2., 1.), 0.001)), 0.);
        let t = textureSampleLevel(image, samp, r + 0.5, lod);
        let c = t.a * s.color.a * edge_aa(length(q) - half.x) * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
        return vec4f(t.rgb * s.color.rgb, 1.) * c;
    }
    if (s.kind == NV12) {
        // The aligned Y plane is followed by interleaved CbCr at half resolution.
        // Clamp to visible texel centres so the driver padding cannot bleed in.
        let dims = textureDimensions(image);
        let xy = clamp(in.t, vec2f(0.5), s.uv.zw - 0.5);
        // BT.709. Most videos keep black at 16 and white at 235.
        let wide = select(vec3f(1.16438, 16. / 255., 1.13839), vec3f(1., 0., 1.), s.stroke > 0.5);
        let y = (textureSampleLevel(image, samp, xy / vec2f(dims), 0.0).r - wide.y) * wide.x;
        // Color has half the detail: blended by hand, as its two parts share the plane.
        let at = xy * 0.5 - 0.5;
        let last = vec2i(s.uv.zw * 0.5) - 1;
        let a = clamp(vec2i(floor(at)), vec2i(0), last);
        let b = clamp(vec2i(floor(at)) + 1, vec2i(0), last);
        let k = fract(at);
        let down = i32(dims.y / 3u * 2u);
        let c = mix(
            mix(chroma(a.x, down + a.y), chroma(b.x, down + a.y), k.x),
            mix(chroma(a.x, down + b.y), chroma(b.x, down + b.y), k.x), k.y);
        let u = (c.x - 128.0/255.0) * wide.z;
        let v = (c.y - 128.0/255.0) * wide.z;
        let rgb = clamp(vec3f(y + 1.5748*v, y - 0.187324*u - 0.468124*v, y + 1.8556*u), vec3f(0.), vec3f(1.));
        return vec4f(rgb, 1.) * s.color.a * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == HALF) {
        let t = textureSampleLevel(image, samp, in.t, 0.0);
        return t * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == GLYPH) {
        cov = textureSampleLevel(glyphs, samp, in.t, 0.0).r;
        if (s.radius.y > 0.0) {
            let edge = s.radius.x;
            let amount = smoothstep(edge - s.radius.y, edge + s.radius.y, select(p.y, p.x, s.stroke > 0.0));
            color = mix(s.color2, s.color, amount);
        }
    } else if (s.kind == SPRITE) {
        let t = textureSampleLevel(sprites, samp, in.t, 0.0);
        color = vec4f(t.rgb / max(t.a, 1e-4), t.a * s.color.a);
    } else if (s.kind == LINE) {
        let a = s.rect.xy;
        let ab = s.rect.zw - a;
        let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-5), 0.0, 1.0);
        let d = length(p - a - ab * h) - s.stroke;
        cov = edge_aa(d);
    } else if (s.kind == ARC) {
        // radius.x = start angle, radius.y = sweep, round caps
        let q = p - center;
        let rr = min(half.x, half.y) - s.stroke;
        var ang = atan2(q.y, q.x) - s.radius.x;
        ang = ang - floor(ang / 6.2831853) * 6.2831853;
        var d: f32;
        if (ang <= s.radius.y) {
            d = abs(length(q) - rr) - s.stroke;
        } else {
            let e0 = vec2f(cos(s.radius.x), sin(s.radius.x)) * rr;
            let e = s.radius.x + s.radius.y;
            let e1 = vec2f(cos(e), sin(e)) * rr;
            d = min(length(q - e0), length(q - e1)) - s.stroke;
        }
        cov = edge_aa(d);
        // The round cap before the start keeps the start color.
        var at = clamp(ang / max(s.radius.y, 1e-3), 0.0, 1.0);
        if (ang > s.radius.y && 6.2831853 - ang < ang - s.radius.y) {
            at = 0.0;
        }
        color = mix(s.color, s.color2, at);
    } else {
        let d = sd_squircle(p - center, half, s.radius, s.power).x;
        if (s.stroke > 0.0) {
            cov = edge_aa(abs(d + s.stroke * 0.5) - s.stroke * 0.5);
        } else if (s.soft > 0.0) {
            cov = 1.0 / (1.0 + exp(d / (s.soft * 0.42)));
        } else {
            cov = edge_aa(d);
        }
        if (s.kind == IMAGE) {
            let texels = abs(s.uv.zw - s.uv.xy) * vec2f(textureDimensions(image));
            let ratio = texels / max(half * 2.0, vec2f(1.0));
            let lod = max(log2(max(max(ratio.x, ratio.y), 0.001)), 0.0);
            let t = textureSampleLevel(image, samp, in.t, lod);
            color = vec4f(t.rgb * s.color.rgb, t.a * s.color.a);
        } else {
            let t = clamp(dot((p - s.rect.xy) / max(half * 2.0, vec2f(1.0)), s.uv.xy), 0.0, 1.0);
            color = mix(s.color, s.color2, t);
        }
    }

    let a = color.a * cov * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    return vec4f(color.rgb * a, a);
}
