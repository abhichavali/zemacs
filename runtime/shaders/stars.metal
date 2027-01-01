// A night sky: three depths of stars, passing at three speeds, some of them flickering.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    // A little of the accent's light low down, as there is over a town.
    float down = at.y / e.size.y;
    float3 c = mix(e.page.rgb, e.accent.rgb, 0.10 * much * pow(down, 3.0));
    float3 ink = e.light > 0.5 ? e.accent.rgb : mix(e.text.rgb, float3(1), 0.5);
    for (int i = 0; i < 3; i++) {
        float k = float(i);
        float cell = 74.0 - 18.0 * k;
        float2 p = at + float2(e.time * (2.4 - 0.7 * k), 41.0 * k);
        float2 id = floor(p / cell);
        float h = hash(id + 17.0 * k);
        if (h < 0.55) continue;
        // Kept off the edges of its square, or it is cut by them.
        float2 middle = (id + 0.12 + 0.76 * float2(hash(id + 3.1), hash(id + 7.7))) * cell;
        float r = (0.45 + 0.75 * hash(id + 11.0)) * (1.0 - 0.18 * k);
        float d = length(p - middle);
        float blink = 0.72 + 0.28 * sin(e.time * (0.6 + 2.0 * h) + 40.0 * h);
        float star = clamp((r - d) * e.scale + 0.5, 0.0, 1.0) + 0.22 * exp(-d * d / (r * r * 7.0));
        float3 tone = mix(ink, h > 0.8 ? e.function.rgb : e.keyword.rgb, 0.35 * hash(id + 29.0));
        c = mix(c, tone, clamp(star * blink * (0.95 - 0.22 * k) * much * 1.35, 0.0, 1.0));
    }
    return float4(c, 1);
}
