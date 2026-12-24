// One vertex shader and small fragment shaders: an uber shader makes every layer pay for the registers of the most
// expensive one. Colours are gamma-encoded sRGB and premultiplied everywhere, as in CSS and design tools.
//
// `Inst` is shared by every pipeline; the fields that change meaning are described at each fragment shader.
struct Inst {
  rect: vec4f,   // x y w h in canvas pixels, before rotation
  uv: vec4f,     // origin and size of the part of the texture shown
  bound: vec4f,  // sampling never leaves (u0 v0 u1 v1)
  c0: vec4f,
  c1: vec4f,
  e: vec4f,      // corner extent, top-left clockwise
  n: vec4f,      // corner exponent, same order
  aux: vec4f,
  xf: vec4f,     // cos, sin, opacity, padding of the quad
  tgt: vec4f,    // attachment size, canvas position of its first pixel
}
@group(0) @binding(0) var<storage, read> insts: array<Inst>;

struct V {
  @builtin(position) pos: vec4f,
  @location(0) p: vec2f,                      // from the centre of the rectangle, unrotated
  @location(1) @interpolate(flat) i: u32,
}

@vertex fn vs_quad(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> V {
  let l = insts[i];
  let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
  let half = l.rect.zw * 0.5 + l.xf.w;
  let centre = l.rect.xy + l.rect.zw * 0.5;
  var p = corner * half;
  var q = centre + vec2f(p.x * l.xf.x - p.y * l.xf.y, p.x * l.xf.y + p.y * l.xf.x);
  // Software adapters take minutes for a triangle that reaches millions of pixels outside the attachment.
  let lo = l.tgt.zw - 4096.0;
  let hi = l.tgt.zw + l.tgt.xy + 4096.0;
  if (l.xf.y == 0.0) {
    let near = clamp(q, lo, hi);
    p += (near - q) * l.xf.x;
    q = near;
  } else if (max(half.x, half.y) > 32768.0) {
    // It cannot be cut along its own sides: the attachment is what there is to cover.
    q = l.tgt.zw + (corner * 0.5 + 0.5) * l.tgt.xy;
    let d = q - centre;
    p = vec2f(d.x * l.xf.x + d.y * l.xf.y, d.y * l.xf.x - d.x * l.xf.y);
  }
  let ndc = (q - l.tgt.zw) / l.tgt.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
  return V(vec4f(ndc, 0.0, 1.0), p, i);
}

// ---------------------------------------------------------------- distances

fn cover(d: f32) -> f32 { return clamp(0.5 - d, 0.0, 1.0); }

// Rounded box whose corners have continuous curvature (superellipse; idea from openscreen, MIT).
// Extent and exponent of each corner are computed once on the CPU.
fn sd_box(p: vec2f, half: vec2f, es: vec4f, ns: vec4f) -> f32 {
  let k = select(select(0u, 1u, p.x > 0.0), select(3u, 2u, p.x > 0.0), p.y > 0.0);
  let e = es[k];
  let n = ns[k];
  let q = abs(p) - half + e;
  if (min(q.x, q.y) <= 0.0) { return max(q.x, q.y) - e; }
  let len = pow(pow(q.x, n) + pow(q.y, n), 1.0 / n);
  let g = pow(q / len, vec2f(n - 1.0));
  return (len - e) / length(g);
}
fn sd_ellipse(p: vec2f, half: vec2f) -> f32 {
  let k = length(p / half);
  if (k < 0.2) { return -min(half.x, half.y) * 0.8; }
  return k * (k - 1.0) / length(p / (half * half));
}
// +-0.5 LSB of interleaved gradient noise: an 8-bit gradient shows bands without it.
fn dither(pos: vec2f) -> f32 {
  return (fract(52.9829189 * fract(dot(pos, vec2f(0.06711056, 0.00583715)))) - 0.5) / 255.0;
}

// ---------------------------------------------------------------- shapes
// c0, c1: fill colours (premultiplied); aux: gradient direction divided by its length, stroke width, flags
// (1 ellipse, 2 gradient); bound: stroke colour (premultiplied)
@fragment fn fs_shape(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let flags = u32(l.aux.w);
  let half = l.rect.zw * 0.5;
  var d = 0.0;
  if ((flags & 1u) != 0u) { d = sd_ellipse(v.p, half); } else { d = sd_box(v.p, half, l.e, l.n); }
  let a = cover(d) * min(1.0, l.rect.z) * min(1.0, l.rect.w) * l.xf.z;
  if (a <= 0.0) { return vec4f(0.0); }
  var c = l.c0;
  if ((flags & 2u) != 0u) {
    c = mix(l.c0, l.c1, clamp(dot(v.p, l.aux.xy) + 0.5, 0.0, 1.0));
    c = vec4f(c.rgb + dither(v.pos.xy) * c.a, c.a);
  }
  if (l.aux.z > 0.0) {
    let s = l.bound * (1.0 - cover(d + l.aux.z));
    c = c * (1.0 - s.a) + s;
  }
  return c * a;
}

// Gaussian shadow of a rounded box or ellipse: exact along x, integrated numerically along y.
// rect: the shadow's box; c0: colour; e: circular radii; bound: centre (relative) and half size of the shape that
// casts it, whose inside is left out; c1, n: corners of that shape; aux: sigma, ellipse
fn erf2(x: vec2f) -> vec2f {
  let s = sign(x);
  let a = abs(x);
  let r = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
  let r2 = r * r;
  return s - s / (r2 * r2);
}
@fragment fn fs_shadow(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let ellipse = l.aux.y > 0.5;
  let sp = v.p - l.bound.xy;
  var d = 0.0;
  if (ellipse) { d = sd_ellipse(sp, l.bound.zw); } else { d = sd_box(sp, l.bound.zw, l.c1, l.n); }
  let outside = 1.0 - cover(d + 1.0);
  if (outside <= 0.0) { return vec4f(0.0); }
  let sigma = l.aux.x;
  let half = l.rect.zw * 0.5;
  let lo = clamp(v.p.y - 3.0 * sigma, -half.y, half.y);
  let hi = clamp(v.p.y + 3.0 * sigma, -half.y, half.y);
  let dy = (hi - lo) / 8.0;
  var sum = 0.0;
  for (var k = 0u; k < 8u; k++) {
    let y = lo + dy * (f32(k) + 0.5);
    var x = vec2f(half.x);
    if (ellipse) {
      let t = y / half.y;
      x = vec2f(half.x * sqrt(max(0.0, 1.0 - t * t)));
    } else {
      let r = select(l.e.xy, l.e.wz, y > 0.0);
      let u = max(vec2f(0.0), abs(y) - half.y + r);
      x = half.x - r + sqrt(max(vec2f(0.0), r * r - u * u));
    }
    let t = (y - v.p.y) / sigma;
    let w = erf2(vec2f(v.p.x + x.x, v.p.x - x.y) * (0.70710678 / sigma));
    sum += exp(-0.5 * t * t) * 0.5 * (w.x - w.y);
  }
  let a = clamp(sum * dy * 0.39894228 / sigma, 0.0, 1.0) * outside * l.xf.z;
  return l.c0 * clamp(a + dither(v.pos.xy) * step(0.002, a), 0.0, 1.0);
}

// Four slow colour fields mixed in OKLab, where halfway between two saturated colours is not grey.
// c0, c1, e, n: OKLab colours; aux: phase
fn oklab_to_srgb(c: vec3f) -> vec3f {
  let l = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
  let m = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
  let s = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
  let q = vec3f(l * l * l, m * m * m, s * s * s);
  let r = max(vec3f(0.0), vec3f(
    dot(q, vec3f(4.0767416621, -3.3077115913, 0.2309699292)),
    dot(q, vec3f(-1.2684380046, 2.6097574011, -0.3413193965)),
    dot(q, vec3f(-0.0041960863, -0.7034186147, 1.7076147010))));
  return clamp(select(1.055 * pow(r, vec3f(1.0 / 2.4)) - 0.055, r * 12.92, r <= vec3f(0.0031308)), vec3f(0.0), vec3f(1.0));
}
@fragment fn fs_mesh(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let t = l.aux.x;
  let p = v.p / (l.rect.zw * 0.5);
  let q = p + 0.28 * sin(p.yx * vec2f(2.3, 1.9) + t * vec2f(0.31, -0.23) + vec2f(0.0, 1.7))
            + 0.10 * sin(p.yx * vec2f(4.7, 5.3) - t * vec2f(0.19, 0.27));
  let d0 = q - vec2f(-0.75 + 0.30 * sin(t * 0.23), -0.70 + 0.28 * cos(t * 0.19));
  let d1 = q - vec2f(0.80 + 0.26 * cos(t * 0.17 + 1.0), -0.45 + 0.34 * sin(t * 0.21 + 2.0));
  let d2 = q - vec2f(0.55 + 0.34 * sin(t * 0.15 + 4.0), 0.80 + 0.24 * cos(t * 0.25));
  let d3 = q - vec2f(-0.65 + 0.32 * cos(t * 0.18 + 3.0), 0.65 + 0.30 * sin(t * 0.16 + 1.0));
  let w = exp(-1.7 * vec4f(dot(d0, d0), dot(d1, d1), dot(d2, d2), dot(d3, d3)));
  let c = (l.c0.xyz * w.x + l.c1.xyz * w.y + l.e.xyz * w.z + l.n.xyz * w.w) / (w.x + w.y + w.z + w.w);
  return vec4f(oklab_to_srgb(c) + dither(v.pos.xy), 1.0) * l.xf.z;
}

// Pieces of a line, united with a MAX blend so that joins of translucent lines do not show.
// c0: colour; aux: half length, radius, kind (0 capsule, 1 rounded triangle); bound: base x, half base, tip x, rounding
@fragment fn fs_stroke(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  if (l.aux.z < 0.5) {
    let d = length(vec2f(max(abs(v.p.x) - l.aux.x, 0.0), v.p.y)) - l.aux.y;
    return l.c0 * cover(d) * min(1.0, 2.0 * l.aux.y);
  }
  let p = vec2f(v.p.x, abs(v.p.y));
  let a = vec2f(l.bound.x, l.bound.y);
  let b = vec2f(l.bound.z, 0.0);
  let ab = b - a;
  let ap = p - a;
  let side = length(ap - ab * clamp(dot(ap, ab) / dot(ab, ab), 0.0, 1.0));
  let base = length(vec2f(p.x - a.x, max(p.y - a.y, 0.0)));
  let inside = p.x > a.x && (ab.x * ap.y - ab.y * ap.x) < 0.0;
  let d = min(side, base) * select(1.0, -1.0, inside) - l.bound.w;
  return l.c0 * cover(d);
}

// Darkens what is below without covering what is transparent (its blend only scales the destination colour).
// rect: the quad; bound: centre (relative) and half size of the lit area; aux: dim, feather
@fragment fn fs_spotlight(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let d = sd_box(v.p - l.bound.xy, l.bound.zw, l.e, l.n);
  let k = select(1.0 - cover(d), smoothstep(0.0, max(l.aux.y, 1e-3), d), l.aux.y > 1.0);
  return vec4f(0.0, 0.0, 0.0, k * l.aux.x);
}

// ---------------------------------------------------------------- textures

@group(1) @binding(0) var samp: sampler;
@group(1) @binding(1) var tex: texture_2d<f32>;

// Turns of a loop. The limit is for the software adapter of Windows: when a target has a single pixel, the lanes left
// over run too, with the numbers of whatever was drawn before (a stroke's width became a million turns).
fn taps(n: f32, most: u32) -> u32 { return min(u32(n), most); }
fn at(l: Inst, p: vec2f) -> vec2f { return l.uv.xy + (p / l.rect.zw + 0.5) * l.uv.zw; }
fn pick(uv: vec2f, bound: vec4f) -> vec4f { return textureSampleLevel(tex, samp, clamp(uv, bound.xy, bound.zw), 0.0); }

// Images, blurred layers, cursors. aux: texels per pixel (x, y), brightness, flags (1 dither, 2 nearest)
@fragment fn fs_sprite(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let a = cover(sd_box(v.p, l.rect.zw * 0.5, l.e, l.n)) * l.xf.z;
  if (a <= 0.0) { return vec4f(0.0); }
  let flags = u32(l.aux.w);
  let size = vec2f(textureDimensions(tex));
  var uv = at(l, v.p);
  if ((flags & 2u) != 0u) { uv = (floor(uv * size) + 0.5) / size; }
  // The mip just below the footprint plus four taps: trilinear filtering alone would be visibly soft.
  let m = max(l.aux.x, l.aux.y);
  let lod = floor(log2(max(m, 1.0)) + 0.01);
  var c = vec4f(0.0);
  if (m / exp2(lod) > 1.02) {
    let foot = l.aux.xy / size * 0.25;
    for (var k = 0u; k < 4u; k++) {
      let o = vec2f(f32(k & 1u), f32(k >> 1u)) * 2.0 - 1.0;
      c += textureSampleLevel(tex, samp, clamp(uv + o * foot, l.bound.xy, l.bound.zw), lod) * 0.25;
    }
  } else {
    c = textureSampleLevel(tex, samp, clamp(uv, l.bound.xy, l.bound.zw), lod);
  }
  var rgb = c.rgb * l.aux.z;
  if ((flags & 1u) != 0u) { rgb += dither(v.pos.xy) * c.a; }
  return vec4f(clamp(rgb, vec3f(0.0), vec3f(c.a)), c.a) * a;
}
// The texture's alpha in one colour (c0)
@fragment fn fs_tint(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  return l.c0 * pick(at(l, v.p), l.bound).a * l.xf.z;
}
// Glyphs: coverage in the red channel, colour in c0
@fragment fn fs_glyph(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  return l.c0 * textureSampleLevel(tex, samp, at(l, v.p), 0.0).r;
}
// Sprite exposed along aux.xy pixels, aux.z taps
@fragment fn fs_smear(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let n = taps(l.aux.z, 64u);
  // The travel is in canvas pixels and the sprite may be rotated.
  let r = vec2f(l.aux.x * l.xf.x + l.aux.y * l.xf.y, l.aux.y * l.xf.x - l.aux.x * l.xf.y);
  var c = vec4f(0.0);
  for (var k = 0u; k < n; k++) {
    c += pick(at(l, v.p + r * ((f32(k) + 0.5) / f32(n) - 0.5)), l.bound);
  }
  return c / f32(n) * l.xf.z;
}

// ---------------------------------------------------------------- NV12 video

struct Yuv { r: vec4f, g: vec4f, b: vec4f }   // rgb = M * (y, u, v, 1): matrix and range in one
@group(1) @binding(2) var tex_uv: texture_2d<f32>;
@group(1) @binding(3) var<uniform> yuv: Yuv;

// Catmull-Rom in 5 bilinear taps (corners dropped): keeps screen text crisp when zoomed in.
fn luma_sharp(uv: vec2f, b: vec4f) -> f32 {
  let size = vec2f(textureDimensions(tex));
  let p = uv * size - 0.5;
  let f = fract(p);
  let c = floor(p) + 0.5;
  let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
  let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
  let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
  let w3 = f * f * (-0.5 + 0.5 * f);
  let w12 = w1 + w2;
  let p0 = clamp((c - 1.0) / size, b.xy, b.zw);
  let p12 = clamp((c + w2 / w12) / size, b.xy, b.zw);
  let p3 = clamp((c + 2.0) / size, b.xy, b.zw);
  let k = vec4f(w12.x * w0.y, w0.x * w12.y, w3.x * w12.y, w12.x * w3.y);
  let mid = w12.x * w12.y;
  let s = textureSampleLevel(tex, samp, p12, 0.0).r * mid
    + textureSampleLevel(tex, samp, vec2f(p12.x, p0.y), 0.0).r * k.x
    + textureSampleLevel(tex, samp, vec2f(p0.x, p12.y), 0.0).r * k.y
    + textureSampleLevel(tex, samp, vec2f(p3.x, p12.y), 0.0).r * k.z
    + textureSampleLevel(tex, samp, vec2f(p12.x, p3.y), 0.0).r * k.w;
  return clamp(s / (mid + k.x + k.y + k.z + k.w), 0.0, 1.0);
}
// aux: texels per pixel (x, y), brightness
@fragment fn fs_video(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let a = cover(sd_box(v.p, l.rect.zw * 0.5, l.e, l.n)) * l.xf.z;
  if (a <= 0.0) { return vec4f(0.0); }
  let uv = at(l, v.p);
  let m = l.aux.xy;
  let size = vec2f(textureDimensions(tex));
  // Recordings of dense displays are drawn 2-3 times smaller. One bilinear tap would skip texels and make text
  // shimmer, so the taps are spread over the footprint; bilinear filtering already covers one texel of it.
  let n = vec2u(clamp(ceil(m - 0.01), vec2f(1.0), vec2f(4.0)));
  let foot = sqrt(max(vec2f(0.0), m * m - 1.0)) / size;
  var s = vec3f(0.0);
  for (var j = 0u; j < n.y; j++) {
    for (var i = 0u; i < n.x; i++) {
      let o = (vec2f(f32(i), f32(j)) + 0.5) / vec2f(n) - 0.5;
      let t = clamp(uv + o * foot, l.bound.xy, l.bound.zw);
      s += vec3f(textureSampleLevel(tex, samp, t, 0.0).r, textureSampleLevel(tex_uv, samp, t, 0.0).rg);
    }
  }
  s /= f32(n.x * n.y);
  let sharp = 1.0 - smoothstep(0.8, 1.0, max(m.x, m.y));
  if (sharp > 0.0) { s.x = mix(s.x, luma_sharp(uv, l.bound), sharp); }
  let c = vec4f(s, 1.0);
  let rgb = vec3f(dot(yuv.r, c), dot(yuv.g, c), dot(yuv.b, c));
  return vec4f(clamp(clamp(rgb, vec3f(0.0), vec3f(1.0)) * l.aux.z, vec3f(0.0), vec3f(1.0)), 1.0) * a;
}

// ---------------------------------------------------------------- filters (whole-target passes)

// Half size with a 4x4 texel box; aux: texel size
@fragment fn fs_down(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let uv = at(l, v.p);
  var c = vec4f(0.0);
  for (var k = 0u; k < 4u; k++) {
    c += pick(uv + (vec2f(f32(k & 1u), f32(k >> 1u)) * 2.0 - 1.0) * l.aux.xy, l.bound);
  }
  return c * 0.25;
}
// Exact 2x2 box, for mip chains
@fragment fn fs_half(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  return pick(at(l, v.p), l.bound);
}
// One direction of a Gaussian, two texels per tap. aux: step (one texel), sigma in texels, pairs of taps
@fragment fn fs_gauss(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let uv = at(l, v.p);
  let k = -0.5 / (l.aux.z * l.aux.z);
  var c = pick(uv, l.bound);
  var total = 1.0;
  let n = taps(l.aux.w, 12u);
  for (var i = 0u; i < n; i++) {
    let x = f32(i) * 2.0 + 1.0;
    let a = exp(k * x * x);
    let b = exp(k * (x + 1.0) * (x + 1.0));
    let w = a + b;
    let o = l.aux.xy * (x + b / max(w, 1e-12));
    c += (pick(uv + o, l.bound) + pick(uv - o, l.bound)) * w;
    total += 2.0 * w;
  }
  return c / total;
}
// One output pixel = the mean of one block. aux: size of a block in uv, taps per side
@fragment fn fs_blocks(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let uv = at(l, v.p);
  let n = taps(l.aux.z, 8u);
  var c = vec4f(0.0);
  for (var j = 0u; j < n; j++) {
    for (var i = 0u; i < n; i++) {
      let o = (vec2f(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
      c += pick(uv + o * l.aux.xy, l.bound);
    }
  }
  return c / f32(n * n);
}

// ---------------------------------------------------------------- groups
// rect: the group's canvas in its own pixels; uv: 1 / texture size and canvas position of its first texel;
// c0, c1, e: rows of the matrix that takes a canvas point to the parent (homogeneous); bound: clip centre and half
// size; n: clip corner extent and exponent, centre of the zoom blur; aux: pan, zoom, taps; c0.w: mip level the taps
// read, so that a long exposure does not look like a row of copies; xf.xy and c1.w, e.w: first and last canvas point
// that the texture holds
@vertex fn vs_group(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> V {
  let l = insts[i];
  let corner = vec2f(f32(v & 1u), f32(v >> 1u));
  let p = l.rect.xy - l.xf.w + corner * (l.rect.zw + 2.0 * l.xf.w);
  let h = vec3f(p, 1.0);
  let q = vec3f(dot(l.c0.xyz, h), dot(l.c1.xyz, h), dot(l.e.xyz, h));
  let x = (q.x - l.tgt.z * q.z) / l.tgt.x * 2.0 - q.z;
  let y = q.z - (q.y - l.tgt.w * q.z) / l.tgt.y * 2.0;
  return V(vec4f(x, y, 0.0, q.z), p, i);
}
fn exposure(l: Inst, p: vec2f, k: u32) -> vec2f {
  let f = (f32(k) + 0.5) / l.aux.w - 0.5;
  let q = p - (l.aux.xy + (p - l.n.zw) * l.aux.z) * f;
  return (clamp(q, l.xf.xy + 0.5, vec2f(l.c1.w, l.e.w) - 0.5) - l.uv.zw) * l.uv.xy;
}
fn group_mask(l: Inst, p: vec2f, px: vec2f) -> f32 {
  // px = size of one screen pixel in canvas units, along each axis
  let c = p - l.rect.xy - l.rect.zw * 0.5;
  let edge = (abs(c) - l.rect.zw * 0.5) / px;
  let d = sd_box(p - l.bound.xy, l.bound.zw, vec4f(l.n.x), vec4f(l.n.y)) / max(px.x, px.y);
  return cover(max(edge.x, edge.y)) * cover(d) * l.xf.z;
}
@fragment fn fs_group(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let a = group_mask(l, v.p, vec2f(1.0));
  if (a <= 0.0) { return vec4f(0.0); }
  let n = taps(l.aux.w, 48u);
  var c = vec4f(0.0);
  for (var k = 0u; k < n; k++) {
    c += textureSampleLevel(tex, samp, exposure(l, v.p, k), l.c0.w);
  }
  return c / f32(n) * a;
}
@fragment fn fs_tilt(v: V) -> @location(0) vec4f {
  let l = insts[v.i];
  let dx = dpdx(v.p);
  let dy = dpdy(v.p);
  let a = group_mask(l, v.p, max(vec2f(1e-4), abs(dx) + abs(dy)));
  if (a <= 0.0) { return vec4f(0.0); }
  let n = taps(l.aux.w, 48u);
  var c = vec4f(0.0);
  for (var k = 0u; k < n; k++) {
    c += textureSampleGrad(tex, samp, exposure(l, v.p, k), dx * l.uv.xy, dy * l.uv.xy);
  }
  return c / f32(n) * a;
}

// ---------------------------------------------------------------- RGB -> NV12, BT.709 limited
// Render passes instead of compute, so that the targets may later be planes of an encoder's own surface.

@fragment fn fs_to_y(v: V) -> @location(0) vec4f {
  let c = textureLoad(tex, vec2i(v.pos.xy), 0).rgb;
  return vec4f((16.0 + 219.0 * dot(c, vec3f(0.2126, 0.7152, 0.0722))) / 255.0, 0.0, 0.0, 1.0);
}
@fragment fn fs_to_uv(v: V) -> @location(0) vec4f {
  // A linear sample on the corner shared by 4 pixels is their exact mean.
  let c = textureSampleLevel(tex, samp, v.pos.xy * 2.0 / vec2f(textureDimensions(tex)), 0.0).rgb;
  let u = dot(c, vec3f(-0.114572, -0.385428, 0.5));
  let w = dot(c, vec3f(0.5, -0.454153, -0.045847));
  return vec4f((vec2f(u, w) * 224.0 + 128.0) / 255.0, 0.0, 1.0);
}
