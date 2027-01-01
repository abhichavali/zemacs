// The page's own colour with soft hills of two others in it, drifting so slowly that
// it is only ever different and never seen to move.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    float2 p = at / 760.0;
    float t = e.time * 0.02;
    float2 bend = float2(fbm(p + t, 3), fbm(p + 5.2 - t, 3)) - 0.5;
    float a = smoothstep(0.42, 0.78, fbm(p * 1.1 + 1.6 * bend + float2(t, 0), 3));
    float b = smoothstep(0.45, 0.80, fbm(p * 1.3 - 1.4 * bend + float2(9.0, -t), 3));
    float dark = smoothstep(0.40, 0.75, fbm(p * 0.8 + bend + 21.0, 2));
    float3 c = e.page.rgb;
    float most = e.light > 0.5 ? 0.14 : 0.105;
    c = mix(c, e.light > 0.5 ? c * 0.96 : c * 0.55, dark * 0.9 * much);
    c = mix(c, e.accent.rgb, a * most * 2.0 * much);
    c = mix(c, e.function.rgb, b * most * 1.6 * much);
    return float4(c, 1);
}
