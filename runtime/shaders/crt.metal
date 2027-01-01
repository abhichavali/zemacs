// The glass of an old terminal: lines of phosphor that glow into one another, darker
// at the corners, and a beam that goes down it.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    float2 uv = at / e.size * 2.0 - 1.0;
    float3 glow = mix(e.page.rgb, e.accent.rgb, e.light > 0.5 ? 0.05 : 0.10 * (0.6 + much));
    // One line to three points, on whole pixels so that none is thicker than the next.
    float period = max(3.0, round(3.0 * e.scale));
    float row = fmod(floor(at.y * e.scale), period) / period;
    float lit = 0.5 + 0.5 * cos((row - 0.4) * 6.2831853);
    float beam = fract(at.y / e.size.y - e.time * 0.045);
    float sweep = exp(-beam * 9.0) * 0.55;
    float hum = 0.985 + 0.015 * sin(e.time * 7.0);
    float corner = 1.0 - 0.75 * much * smoothstep(0.35, 1.75, dot(uv, uv));
    float bright = (0.30 + 0.62 * lit + sweep) * hum * corner;
    float3 low = e.light > 0.5 ? e.page.rgb * 0.93 : e.page.rgb * 0.45;
    return float4(mix(e.page.rgb, mix(low, glow, bright), min(1.0, much * 1.7)), 1);
}
