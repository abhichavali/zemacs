// What stands before every shader an author writes. Theirs is one function,
//
//     float4 paint(float2 at, thread const Env& e)
//
// which answers the colour of one point: `at` is in points from the top left, and
// the colour is not multiplied by its alpha. `docs/graphics.org` is the account of
// it; what is here is all there is.

#include <metal_stdlib>
using namespace metal;

struct Env {
    float time;      // seconds, the same for every point of a picture
    float2 size;     // points
    float2 pointer;  // points from the top left, or somewhere less than 0
    float scale;     // pixels to a point
    float light;     // 1 for a theme with a light page, or 0
    // The theme's: the page and the words on it, and four of its colours.
    float4 page, text, accent, function, string, keyword;
    float arg[16];   // `:args', and 0 for the rest of them
    float4 ink[8];   // `:inks'
};

struct EnvRaw { float4 a, b, face[6], arg[4], ink[8]; };
struct EnvIn { float4 at [[position]]; float4 v [[user(locn0)]]; float2 uv [[user(locn1)]]; };

// A number from 0 to 1 that looks like no other point's.
static float hash(float2 p) {
    float3 q = fract(float3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Hills and valleys about a unit across, from 0 to 1.
static float noise(float2 p) {
    float2 i = floor(p), f = fract(p);
    f = f * f * f * (f * (f * 6 - 15) + 10);
    return mix(mix(hash(i), hash(i + float2(1, 0)), f.x), mix(hash(i + float2(0, 1)), hash(i + 1), f.x), f.y);
}

// The same with smaller ones on them, and smaller on those: clouds.
static float fbm(float2 p, int octaves = 4) {
    float sum = 0, much = 0.5, all = 0;
    for (int i = 0; i < octaves; i++) {
        sum += much * noise(p);
        all += much;
        p = float2x2(1.6, 1.2, -1.2, 1.6) * p + 17.3;
        much *= 0.5;
    }
    return sum / all;
}

// How bright a colour looks.
static float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }
