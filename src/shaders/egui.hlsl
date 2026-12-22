// The two shaders of the box renderer (src/d3d.rs). Compiled bytecode: egui_vs.cso / egui_ps.cso.
// After changing this file run scripts\compile-shaders.ps1 and commit the two .cso files.
// The pixel shader adds a very fine fixed noise (under half a colour step) so slow fades don't show
// stripes. It depends only on the pixel's place, never on time, and leaves exact colours as they are.
// A picture marked "tinted" (u moved up by 16, see `TINT_UV` in src/fence_view.rs: icon tint) is drawn
// as its own brightness in the vertex's colour. Everything else has u far below 8 and is not touched.
cbuffer C : register(b0) { float2 screen; float2 pad; };
struct VSIn { float2 pos : POSITION; float2 uv : TEXCOORD; float4 col : COLOR; };
struct PSIn { float4 pos : SV_POSITION; float2 uv : TEXCOORD; float4 col : COLOR; };
PSIn vs(VSIn i) {
    PSIn o;
    o.pos = float4(2.0 * i.pos.x / screen.x - 1.0, 1.0 - 2.0 * i.pos.y / screen.y, 0.0, 1.0);
    o.uv = i.uv;
    o.col = i.col;
    return o;
}
Texture2D t : register(t0);
SamplerState smp : register(s0);
float4 ps(PSIn i) : SV_TARGET {
    float2 uv = i.uv;
    float tinted = step(8.0, uv.x);
    uv.x -= 16.0 * tinted;
    float4 s = t.Sample(smp, uv);
    // Colours are premultiplied, so the brightness already has the see-through parts in it.
    if (tinted > 0.0) s.rgb = dot(s.rgb, float3(0.2126, 0.7152, 0.0722)).xxx;
    float4 c = i.col * s;
    if (c.a > 0.0) {
        // Interleaved gradient noise, within +-0.49 / 255: an exact 8-bit value rounds back to itself.
        float n = frac(52.9829189 * frac(dot(i.pos.xy, float2(0.06711056, 0.00583715))));
        float d = (n - 0.5) * (0.98 / 255.0);
        // The same step on colour and alpha, so a valid premultiplied colour (rgb <= a) stays valid.
        // Not cut to rgb <= a: egui's own see-through light colours are brighter than their alpha
        // on purpose, and cutting them would change how they look.
        c = saturate(c + d);
    }
    return c;
}
