// Light on the floor of a pool: bright threads where the ripples gather it.
// arg[0]: how much of it there is, 0 to 1.

float4 paint(float2 at, thread const Env& e) {
    float much = e.arg[0];
    float t = e.time * 0.32 + 23.0;
    // The ripples repeat; bent a little, nobody sees where.
    at += 70.0 * (float2(noise(at / 240.0), noise(at / 260.0 + 9.0)) - 0.5);
    float2 p = fmod(at / 290.0 * 6.2831853, 6.2831853) - 250.0;
    float2 i = p;
    float c = 1.0;
    for (int n = 0; n < 4; n++) {
        float k = t * (1.0 - 3.5 / float(n + 1));
        i = p + float2(cos(k - i.x) + sin(k + i.y), sin(k - i.y) + cos(k + i.x));
        c += 1.0 / length(float2(p.x / (sin(i.x + k) / 0.005), p.y / (cos(i.y + k) / 0.005)));
    }
    c = 1.17 - pow(c / 4.0, 1.4);
    float thread_ = clamp(pow(abs(c), 8.0), 0.0, 1.0);
    // Deeper towards the foot, and less of it reaches there.
    float down = at.y / e.size.y;
    float3 ink = mix(e.accent.rgb, e.function.rgb, 0.5 + 0.5 * sin(at.x / 300.0 + t * 0.2));
    float3 page = mix(e.page.rgb, ink, 0.05 * much * (1.0 - down));
    float most = (e.light > 0.5 ? 0.34 : 0.20) * (1.0 - 0.65 * down);
    return float4(mix(page, ink, thread_ * most * 2.0 * much), 1);
}
