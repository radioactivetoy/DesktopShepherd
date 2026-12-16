// The two shaders of the box renderer (src/d3d.rs). Compiled bytecode: egui_vs.cso / egui_ps.cso.
// After changing this file run scripts\compile-shaders.ps1 and commit the two .cso files.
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
float4 ps(PSIn i) : SV_TARGET { return i.col * t.Sample(smp, i.uv); }
