// Curtains of light in the theme's colours, hanging from the top of the page.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    float2 p = at / 900.0;              // the same size in any window
    float t = e.time * 0.035;
    // Every curtain is a line that wanders, and light falling from it.
    float3 light = 0;
    float3 inks[3] = { e.accent.rgb, e.function.rgb, e.keyword.rgb };
    float down = at.y / e.size.y;
    for (int i = 0; i < 3; i++) {
        float k = float(i);
        float2 q = float2(p.x * (0.9 + 0.35 * k) + t * (k - 0.8), t * 0.7 + 4.1 * k);
        float line = 0.10 + 0.13 * k + 0.42 * (fbm(q, 3) - 0.35);
        float d = down - line;
        // Sharp above it and long below, and in folds.
        float fall = d < 0 ? exp(d * 16.0) : exp(-d * (4.4 - 0.6 * k));
        float folds = 0.55 + 0.45 * noise(float2(p.x * (7.0 + 3.0 * k) + 3.0 * fbm(q * 2.0, 2), t * 2.0 + k));
        light += inks[i] * fall * folds * (0.62 - 0.12 * k);
    }
    float most = e.light > 0.5 ? 0.30 : 0.26;
    float a = clamp(luma(light) * 0.4 + 0.6 * max(light.r, max(light.g, light.b)), 0.0, 1.0);
    float3 ink = light / max(max(light.r, max(light.g, light.b)), 1e-3);
    return float4(mix(e.page.rgb, ink, a * most * 2.0 * much), 1);
}
