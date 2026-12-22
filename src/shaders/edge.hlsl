// The box edge (src/edge.rs), worked out pixel by pixel from the distance to a rounded rectangle:
// plain and two-colour borders, the glass edge, the hover glow, the inner light or shadow and the
// light that follows the mouse. Compiled bytecode:
// edge_vs.cso / edge_ps.cso. After changing this file run scripts\compile-shaders.ps1 and commit
// the .cso files. Everything is in physical pixels. The distance maths is mirrored in Rust
// (edge::rounded_sdf, edge::coverage, edge::inner_fade), keep the two alike.
cbuffer E : register(b0) {
    float4 screen; // xy: size of the picture being drawn into
    float4 rect;   // the box: left, top, right, bottom
    float4 radii;  // top left, top right, bottom right, bottom left
    float4 col;    // first colour
    float4 col2;   // second colour
    float4 par;    // x: what to draw (edge::Kind), yzw: its sizes
    float4 extra;  // the mouse light: xy the pointer, z how far it reaches
};

// Two triangles over the box, made from the vertex number alone.
float4 vs(uint id : SV_VertexID) : SV_POSITION {
    float2 k = float2((id == 1 || id == 4 || id == 5) ? 1.0 : 0.0, (id == 2 || id == 3 || id == 5) ? 1.0 : 0.0);
    float2 at = lerp(rect.xy, rect.zw, k);
    return float4(2.0 * at.x / screen.x - 1.0, 1.0 - 2.0 * at.y / screen.y, 0.0, 1.0);
}

// egui makes see-through colours in linear light: the same here, so the edge looks as it did.
float3 to_linear(float3 v) { return v <= 0.04045 ? v / 12.92 : pow(abs((v + 0.055) / 1.055), 2.4); }
float3 to_gamma(float3 l) { return l <= 0.0031308 ? l * 12.92 : 1.055 * pow(abs(l), 1.0 / 2.4) - 0.055; }
float4 faded(float3 c, float a) { return float4(to_gamma(to_linear(c) * a), a); }

// How brightly the glass edge catches the light (from the top left) where it faces `n`.
float light(float2 n) {
    float key = pow(max(dot(n, float2(-0.6, -0.8)), 0.0), 2.4);
    float back = pow(max(dot(n, float2(0.6, 0.8)), 0.0), 3.0) * 0.18;
    return min(0.10 + key + back, 1.0);
}

// How much of the point `p` is covered by the box blurred by `sigma` (1 deep inside, a half on a
// straight side, less in a corner): the light inside comes from everywhere round the box, so its
// corners are round by themselves. Along x the blur is exact, along y it is added up from 8 rows.
// `near_erf` is the usual close approximation of the error function. Mirrored in edge::inner_fade.
float near_erf(float x) {
    float a = abs(x);
    float d = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    d *= d;
    return sign(x) * (1.0 - 1.0 / (d * d));
}
float blurred_box(float2 p, float2 half_size, float lim, float sigma) {
    float from = max(p.y - 3.0 * sigma, -half_size.y);
    float to = min(p.y + 3.0 * sigma, half_size.y);
    float row_h = (to - from) / 8.0;
    float sum = 0.0;
    [unroll] for (int i = 0; i < 8; i++) {
        float y = from + row_h * (i + 0.5);
        float d = (y - p.y) / sigma;
        // Where this row starts and ends: its two corners may have different radii.
        float2 r = min(y > 0.0 ? radii.wz : radii.xy, lim);
        float2 up = max(abs(y) - half_size.y + r, 0.0);
        float2 side = half_size.x - r + sqrt(max(r * r - up * up, 0.0));
        float across = 0.5 * (near_erf((p.x + side.x) * 0.70710678 / sigma) - near_erf((p.x - side.y) * 0.70710678 / sigma));
        sum += across * exp(-0.5 * d * d);
    }
    return saturate(sum * row_h * 0.39894228 / sigma);
}

float4 ps(float4 pos : SV_POSITION) : SV_TARGET {
    float2 half_size = (rect.zw - rect.xy) * 0.5;
    float2 p = pos.xy - (rect.xy + rect.zw) * 0.5;
    float lim = min(half_size.x, half_size.y);
    float r = p.x > 0.0 ? (p.y > 0.0 ? radii.z : radii.y) : (p.y > 0.0 ? radii.w : radii.x);
    r = min(r, lim);
    float2 q = abs(p) - half_size + r;
    // Distance to the outline: below 0 inside the box.
    float sd = length(max(q, float2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
    // Smooth over one pixel at the outline. In a round corner a slanted edge crosses a pixel over
    // more than its width (up to 1.41 at 45 degrees): smoothing over that keeps the curve even.
    // `slant`: 0 on a straight side, 1 at 45 degrees. Mirrored in edge::coverage.
    float slant = 0.0;
    float soft_px = 1.0;
    if (q.x > 0.0 && q.y > 0.0) {
        float2 n = normalize(q);
        slant = 2.0 * n.x * n.y;
        soft_px = n.x + n.y;
    }
    float inside = saturate(0.5 - sd / soft_px);
    // A thin line looks thinner on a slant: a third of a pixel more there evens it out.
    float line_w = par.y + 0.35 * slant;
    float depth = -sd;
    float4 c = float4(0.0, 0.0, 0.0, 0.0);
    int kind = (int)(par.x + 0.5);
    if (kind == 0) {
        // Border of width par.y, its colour running from the top left to the bottom right.
        float t = saturate(((pos.x - rect.x) / (rect.z - rect.x) + (pos.y - rect.y) / (rect.w - rect.y)) * 0.5);
        c = lerp(col, col2, t) * (inside - saturate(0.5 - (sd + line_w) / soft_px));
    } else if (kind == 1) {
        // Glass: clear for par.y, a bright line par.z wide, then a soft fade par.w wide.
        float2 side = float2(p.x >= 0.0 ? 1.0 : -1.0, p.y >= 0.0 ? 1.0 : -1.0);
        float l;
        if (q.x > 0.0 && q.y > 0.0) {
            l = light(normalize(q) * side);
        } else {
            // A straight side: from the light at one end to the light at the other (a square
            // corner counts as facing halfway).
            bool upright = q.x > q.y;
            float2 axis = upright ? float2(side.x, 0.0) : float2(0.0, side.y);
            float2 along = upright ? float2(0.0, 1.0) : float2(1.0, 0.0);
            float ra = upright ? (side.x > 0.0 ? radii.y : radii.x) : (side.y > 0.0 ? radii.w : radii.x);
            float rb = upright ? (side.x > 0.0 ? radii.z : radii.w) : (side.y > 0.0 ? radii.z : radii.y);
            float from = (upright ? rect.y : rect.x) + ra;
            float to = (upright ? rect.w : rect.z) - rb;
            float u = saturate(((upright ? pos.y : pos.x) - from) / max(to - from, 1.0));
            float2 na = ra > 0.0 ? axis : normalize(axis - along);
            float2 nb = rb > 0.0 ? axis : normalize(axis + along);
            l = lerp(light(na), light(nb), u);
        }
        float a = col.a * l;
        float line_end = par.y + par.z;
        float4 bright = lerp(faded(col.rgb, a), faded(col.rgb, a * 0.9), saturate((depth - par.y) / par.z));
        float4 soft = faded(col.rgb, a * 0.3) * saturate(1.0 - (depth - line_end) / par.w);
        c = lerp(bright, soft, saturate(depth - line_end + 0.5)) * saturate(depth - par.y + 0.5) * inside;
    } else if (kind == 2) {
        // Hover glow: from the edge inwards over par.y.
        float t = saturate(depth / par.y);
        float a = col.a;
        float4 g;
        if (t < 0.1) g = lerp(faded(col.rgb, a), faded(col.rgb, a * 0.72), t / 0.1);
        else if (t < 0.25) g = lerp(faded(col.rgb, a * 0.72), faded(col.rgb, a * 0.42), (t - 0.1) / 0.15);
        else if (t < 0.45) g = lerp(faded(col.rgb, a * 0.42), faded(col.rgb, a * 0.18), (t - 0.25) / 0.2);
        else if (t < 0.7) g = lerp(faded(col.rgb, a * 0.18), faded(col.rgb, a * 0.05), (t - 0.45) / 0.25);
        else g = lerp(faded(col.rgb, a * 0.05), float4(0.0, 0.0, 0.0, 0.0), (t - 0.7) / 0.3);
        c = g * inside;
    } else if (kind == 3) {
        // Inner light or shadow: strongest at the edge, gone par.y further in, its colour running
        // like the border's. Mixed as plain see-through colour, not with `faded`: that makes the
        // weak end of a light fade far too bright, so it looked like a solid frame.
        float sigma = par.y / 2.5;
        [branch] if (inside > 0.0 && depth < 3.0 * sigma) {
            float b = blurred_box(p, half_size, lim, sigma);
            float f = saturate((1.0 - b * b - 0.006) / 0.994);
            float t = saturate(((pos.x - rect.x) / (rect.z - rect.x) + (pos.y - rect.y) / (rect.w - rect.y)) * 0.5);
            float a = col.a * f * inside;
            c = float4(lerp(col.rgb, col2.rgb, t) * a, a);
        }
    } else if (kind == 4) {
        // The line par.y wide, lit around the mouse (extra.xy) and dark extra.z away from it.
        float f = saturate(1.0 - distance(pos.xy, extra.xy) / extra.z);
        c = faded(col.rgb, col.a * f * f * (3.0 - 2.0 * f)) * (inside - saturate(0.5 - (sd + line_w) / soft_px));
    }
    if (c.a > 0.0) {
        // The same fine fixed noise as egui.hlsl, so the fades don't show stripes.
        float n = frac(52.9829189 * frac(dot(pos.xy, float2(0.06711056, 0.00583715))));
        c = saturate(c + (n - 0.5) * (0.98 / 255.0));
    }
    return c;
}
