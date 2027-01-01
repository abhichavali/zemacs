
fragment float4 main0(EnvIn in [[stage_in]], constant EnvRaw& r [[buffer(0)]]) {
    Env e;
    e.size = r.a.xy;
    e.time = r.a.z;
    e.scale = r.a.w;
    e.pointer = r.b.xy;
    e.light = r.b.z;
    e.page = r.face[0];
    e.text = r.face[1];
    e.accent = r.face[2];
    e.function = r.face[3];
    e.string = r.face[4];
    e.keyword = r.face[5];
    for (int i = 0; i < 16; i++) e.arg[i] = r.arg[i >> 2][i & 3];
    for (int i = 0; i < 8; i++) e.ink[i] = r.ink[i];
    float4 c = clamp(paint(in.v.yz, e), 0.0, 1.0);
    // Less than a step of an eighth bit colour, so that a slow fall has no bands.
    float2 px = floor(in.at.xy);
    c.rgb += (fract(52.9829189 * fract(dot(px, float2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
    return c;
}
