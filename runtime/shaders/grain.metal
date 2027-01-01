// The grain of a film, another in every frame, and light that is not quite steady.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    float frame = floor(e.time * 10.0);
    float2 px = floor(at * max(1.0, e.scale * 0.75));
    float fine = hash(px + fmod(frame, 61.0) * float2(37.0, 91.0));
    float coarse = noise(at / 1.6 + fmod(frame, 53.0) * float2(7.3, 3.1));
    float g = (fine * 0.65 + coarse * 0.35 - 0.5) * 2.0;
    float2 uv = at / e.size * 2.0 - 1.0;
    float edge = smoothstep(0.5, 2.0, dot(uv, uv));
    float unsteady = 0.004 * (hash(float2(frame, 1.0)) - 0.5);
    float3 c = mix(e.page.rgb, e.text.rgb, (0.020 + unsteady) * much * 2.0);
    c = mix(c, e.light > 0.5 ? c * 0.92 : c * 0.5, edge * much);
    return float4(c + g * (e.light > 0.5 ? 0.034 : 0.026) * 2.0 * much, 1);
}
