// The shaders every shape on the screen is drawn with. `soft.rs` is the same
// arithmetic in Rust, line for line where it can be, for a machine without a
// graphics card: what is changed in one is changed in the other, and
// `the_two_painters_agree` in `engine/tests.rs` compares them.
//
// A shape is a rectangle whose corners carry two things: which record of `n` it
// is described by, in the red of the colour, and where on the drawing they are,
// in its green and blue. See `Record` in `engine/shape.rs` for what is in one.

#include <metal_stdlib>
using namespace metal;

struct In {
    float4 at [[position]];
    float4 v [[user(locn0)]];
    float2 uv [[user(locn1)]];
};

// How far a point is out of a box round the origin, less than nothing inside it.
// The corners go round from the top left.
static float box(float2 p, float2 half_, float4 r) {
    float2 right = r.yz, left = r.xw;
    float2 side = p.x > 0 ? right : left;
    float c = p.y > 0 ? side.y : side.x;
    float2 q = abs(p) - half_ + c;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - c;
}

static float2 erf2(float2 x) {
    float2 s = sign(x), a = abs(x);
    x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

// One row of a box, spread along it.
static float row(float x, float y, float sigma, float2 half_, float4 r) {
    float2 c = y > 0 ? float2(r.w, r.z) : float2(r.x, r.y);
    float2 d = min(half_.y - c - abs(y), 0.0);
    float2 reach = half_.x - c + sqrt(max(0.0, c * c - d * d));
    float2 i = 0.5 + 0.5 * erf2(float2(x - reach.y, x + reach.x) * (0.70710678 / sigma));
    return i.y - i.x;
}

// A box blurred by a normal curve: along its rows by the integral, which has a
// closed form, and down them by six samples.
static float spread(float2 p, float2 half_, float4 r, float sigma) {
    if (abs(p.y) > half_.y + 3 * sigma || half_.x <= 0 || half_.y <= 0) return 0;
    float lo = clamp(-3 * sigma, p.y - half_.y, p.y + half_.y);
    float hi = clamp(3 * sigma, p.y - half_.y, p.y + half_.y);
    float step_ = (hi - lo) / 6, y = lo + step_ * 0.5, sum = 0;
    for (int i = 0; i < 6; i++, y += step_) {
        sum += row(p.x, p.y - y, sigma, half_, r) * exp(-(y * y) / (2 * sigma * sigma)) * step_;
    }
    return clamp(sum * 0.39894228 / sigma, 0.0, 1.0);
}

// Where along its stops a gradient is.
static float along(int kind, float2 p, float4 a, float4 b) {
    float t;
    if (kind == 1) t = dot(p, a.xy) + a.z;
    else if (kind == 2) t = length((p - a.xy) * a.zw);
    else t = fract(atan2(p.x - a.x, a.y - p.y) / 6.2831853 - a.z);
    if (b.x > 0) t = (t - b.y) * b.z;
    if (b.x == 1) return fract(t);
    if (b.x == 2) return 1 - abs(fract(t * 0.5) * 2 - 1);
    return clamp(t, 0.0, 1.0);
}

// How much of the second of two colours there is at `p`, where the mixture is `f` of
// it: `f`, or all or nothing for a gradient that is dithered in squares `cell` a side
// or, less than nothing, printed in dots. `px` is how large a pixel is.
static float printed(float f, float2 p, float cell, float px) {
    if (cell == 0) return f;
    if (cell > 0) {
        const float order[16] = {0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5};
        int2 at = int2(floor(p / cell + 1e-3)) & 3;
        return f > (order[at.y * 4 + at.x] + 0.5) / 16 ? 1 : 0;
    }
    float2 turned = float2(p.x + p.y, p.x - p.y) * (4.4428829 / -cell);
    float high = 0.5 + 0.25 * (cos(turned.x) + cos(turned.y));
    float soft = min(0.5, 2.2 * px / -cell);
    return f <= 0 ? 0 : f >= 1 ? 1 : clamp((high - (1 - f)) / soft + 0.5, 0.0, 1.0);
}

static float4 stops(device const float4 *s, int count, float t, float2 p, float cell, float px) {
    device const float4 *at = s + count;
    #define AT(i) at[(i) >> 2][(i) & 3]
    if (t <= AT(0)) return s[0];
    for (int i = 1; i < count; i++) {
        float hi = AT(i);
        if (t < hi) return mix(s[i - 1], s[i], printed((t - AT(i - 1)) / max(hi - AT(i - 1), 1e-6), p, cell, px));
    }
    return s[count - 1];
    #undef AT
}

// Less than half a step of an eighth bit colour either way, in no pattern an eye
// finds, so that a slow gradient has no bands in it.
static float grain(float2 at) {
    return (fract(52.9829189 * fract(dot(floor(at), float2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
}

fragment float4 shape(In in [[stage_in]], texture2d<float> tex [[texture(0)]], sampler smp [[sampler(0)]],
                      device const float4 *n [[buffer(0)]]) {
    device const float4 *r = n + int(in.v.x + 0.5);
    int form = int(r[0].x), paint = int(r[0].y), count = int(r[0].z);
    float scale = r[0].w;
    float2 p = in.v.yz;
    float2 q = p - r[1].xy;
    float cover;
    if (form == 3) {
        cover = tex.sample(smp, in.uv).a;
    } else {
        float d = box(q, r[1].zw, r[2]);
        // A shape that is not only moved and made larger has pixels of other sizes
        // in other directions, and the card knows how large they are.
        if (scale <= 0) scale = 1 / max(length(float2(dfdx(d), dfdy(d))), 1e-6);
        cover = clamp(0.5 - (d - r[3].y) * scale, 0.0, 1.0);
        if (form == 0) {
            cover -= clamp(0.5 - (d - r[3].x) * scale, 0.0, 1.0);
        } else if (form == 1) {
            cover = r[1].z < 0 || cover < 1 ? spread(p - r[5].xy, r[5].zw, r[6], r[3].z) * (r[1].z < 0 ? 1 : 1 - cover) : 0;
        } else {
            cover = cover > 0 ? cover * (1 - spread(p - r[5].xy, r[5].zw, r[6], r[3].z)) : 0;
        }
    }
    cover *= r[3].w;
    if (cover <= 0) return 0;
    if (paint == 0) return r[4] * cover + (form == 1 || form == 2 ? grain(in.at.xy) * r[4].a : 0);
    if (paint == 4) {
        // A picture, or part of a page of them, once or again and again.
        float2 u = r[5].x > 0 ? fract(in.uv) : in.uv;
        float4 c = tex.sample(smp, clamp(r[4].xy + u * r[4].zw, r[4].xy + r[5].zw, r[4].xy + r[4].zw - r[5].zw));
        return r[5].y > 0 ? c * cover : float4(c.rgb * c.a, c.a) * cover;
    }
    float4 c = stops(r + 6, count, along(paint, p, r[4], r[5]), p, r[5].w, 1 / max(scale, 1e-6));
    return c * cover + (r[5].w == 0 ? grain(in.at.xy) * c.a * cover : 0);
}

// One way of a blur: the colour is the step from one pixel of the texture to the
// next, how wide the curve is in them, and where the last one of the picture is,
// which the texture goes on past. Two pixels to a sample, the card
// mixing them, so half as many samples as the curve has pixels.
fragment float4 blur(In in [[stage_in]], texture2d<float> tex [[texture(0)]], sampler smp [[sampler(0)]]) {
    float sigma = in.v.z;
    float2 last = in.v.x > 0 ? float2(in.v.w, 1) : float2(1, in.v.w);
    int most = int(ceil(sigma * 3));
    float4 sum = tex.sample(smp, in.uv);
    float all = 1;
    for (int i = 1; i <= most; i += 2) {
        float a = exp(-float(i * i) / (2 * sigma * sigma)), b = exp(-float((i + 1) * (i + 1)) / (2 * sigma * sigma));
        float w = a + b;
        float2 off = in.v.xy * (i + b / w);
        sum += (tex.sample(smp, min(in.uv + off, last)) + tex.sample(smp, in.uv - off)) * w;
        all += 2 * w;
    }
    return sum / all;
}

// The modes in the order `Blend::NAMES` has them.
static float3 blend(int how, float3 b, float3 s) {
    switch (how) {
    case 1: return b * s;
    case 2: return b + s - b * s;
    case 3: return select(1 - 2 * (1 - b) * (1 - s), 2 * b * s, b <= 0.5);
    case 4: return min(b, s);
    case 5: return max(b, s);
    case 6: return select(min(float3(1), b / max(1 - s, 1e-5)), float3(0), b <= 0);
    case 7: return select(1 - min(float3(1), (1 - b) / max(s, 1e-5)), float3(1), b >= 1);
    case 8: return select(1 - 2 * (1 - b) * (1 - s), 2 * b * s, s <= 0.5);
    case 9: {
        float3 d = select(sqrt(b), ((16 * b - 12) * b + 4) * b, b <= 0.25);
        return select(b + (2 * s - 1) * (d - b), b - (1 - 2 * s) * b * (1 - b), s <= 0.5);
    }
    case 10: return abs(b - s);
    case 11: return b + s - 2 * b * s;
    case 12: return min(b + s, 1);
    default: return s;
    }
}

// A picture that was drawn apart, put back: through a matrix, and mixed with what
// is under it. Both are multiplied by their alpha, and so is the answer, which is
// all of the pixel and not something to lay over it.
fragment float4 put(In in [[stage_in]], texture2d<float> tex [[texture(0)]], sampler smp [[sampler(0)]],
                    texture2d<float> under [[texture(1)]], sampler near [[sampler(1)]],
                    device const float4 *n [[buffer(0)]]) {
    device const float4 *r = n + int(in.v.x + 0.5);
    float4 c = tex.sample(smp, in.uv);
    float4 u = float4(c.a > 0 ? c.rgb / c.a : float3(0), c.a);
    u = clamp(float4(dot(u, r[1]), dot(u, r[2]), dot(u, r[3]), dot(u, r[4])) + r[5], 0.0, 1.0);
    u.a *= r[0].x;
    int how = int(r[0].y);
    if (how == 0) return float4(u.rgb * u.a, u.a);
    float4 b = under.sample(near, in.v.yz);
    float3 bc = b.a > 0 ? b.rgb / b.a : float3(0);
    float3 mixed = (1 - b.a) * u.rgb + b.a * blend(how, bc, u.rgb);
    return float4(mixed * u.a + b.rgb * (1 - u.a), u.a + b.a * (1 - u.a));
}

// The picture as sharp between its pixels as on them (Catmull-Rom, in nine looks
// where the card mixes the rest): a curved screen moves all of it by parts of a
// pixel, and text mixed from its four neighbours is soft in some places and not in
// others.
static float3 sharp(texture2d<float> tex, sampler smp, float2 s, float2 size) {
    float2 mid = floor(s - 0.5) + 0.5, f = s - mid;
    float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2;
    float2 at[3] = {(mid - 1) / size, (mid + w2 / w12) / size, (mid + 2) / size}, w[3] = {w0, w12, w3};
    float3 sum = 0;
    for (int y = 0; y < 3; y++)
        for (int x = 0; x < 3; x++) sum += tex.sample(smp, float2(at[x].x, at[y].y)).rgb * (w[x].x * w[y].y);
    return clamp(sum, 0.0, 1.0);
}

// The finished frame behind the glass of a tube: see `engine/tube.rs`.
fragment float4 screen(In in [[stage_in]], texture2d<float> tex [[texture(0)]], sampler smp [[sampler(0)]],
                       texture2d<float> lit [[texture(1)]], sampler mixing [[sampler(1)]],
                       device const float4 *n [[buffer(0)]]) {
    device const float4 *r = n + int(in.v.x + 0.5);
    float scan = r[0].x, glow = r[0].y, k = r[0].z, dim = r[0].w;
    float2 size = r[1].xy, p = in.at.xy, c = p / size * 2 - 1;
    float2 b = c * (1 + k * c.yx * c.yx), s = (b * 0.5 + 0.5) * size;
    float3 col = k > 0 ? sharp(tex, mixing, s, size) : tex.read(uint2(p)).rgb;
    // Not past the middle of the light's last pixel: its texture goes on, with nothing in it.
    float2 last = 2 * ceil(size * 0.5) - 1;
    if (glow > 0) {
        // It falls on what is darker than it is: a bar that is one colour all over stays
        // that colour. And the thicker the light the less of it, or the letters cut out
        // of a bright block would fill up with it.
        float3 e = max(lit.sample(mixing, min(s, last) * in.v.yz).rgb - max(col, r[2].rgb), 0.0);
        float thin = 1 - min(max(e.r, max(e.g, e.b)), 1.0);
        col += e * (2.0 * glow * thin * thin);
    }
    if (scan > 0) {
        // A bright row is a wide one, and fills more of the gap beside it.
        float beam = 0.5 + 0.5 * cos(6.2831853 * s.y / r[1].z);
        float deep = 0.62 * scan * (1 - 0.45 * dot(col, float3(0.299, 0.587, 0.114)));
        col *= (1 - deep * (1 - beam)) * (1 + 0.3 * deep);
    }
    col *= 1 - 0.6 * dim * smoothstep(0.45, 2.0, dot(c, c));
    float2 in_ = clamp((1 - abs(b)) * size * 0.5 + 0.5, 0.0, 1.0);
    return float4(col * in_.x * in_.y + grain(p), 1);
}
