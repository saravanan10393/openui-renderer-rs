//! Shader effects for pictures: each takes the picture as its input and redraws it every
//! frame, so a still photograph moves. Written in SkSL; `picture(uv)` samples the picture
//! scaled to cover the layer.
use fframes::Shader;

const HEADER: &str = r#"
uniform float3 iResolution;
uniform float iTime;
uniform float2 uImageSize;
uniform float4 uParams;
uniform float4 uColor;
uniform shader iChannel0;

float hash(float2 p) { return fract(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float noise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + float2(1.0, 0.0)), f.x), mix(hash(i + float2(0.0, 1.0)), hash(i + float2(1.0, 1.0)), f.x), f.y);
}
float fbm(float2 p) {
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 4; i++) { v += a * noise(p); p *= 2.02; a *= 0.5; }
    return v;
}
half4 picture(float2 uv) {
    float2 box = iResolution.xy;
    float s = max(box.x / uImageSize.x, box.y / uImageSize.y);
    float2 shown = box / s;
    return iChannel0.eval((uImageSize - shown) * 0.5 + clamp(uv, 0.0, 1.0) * shown);
}
"#;

/// Water: the picture wobbles as if seen through a moving surface.
/// uParams: strength, speed, scale.
const RIPPLE: &str = r#"
half4 main(float2 coord) {
    float2 uv = coord / iResolution.xy;
    float t = iTime * uParams.y;
    float2 q = uv * uParams.z;
    float2 d = float2(noise(q * 9.0 + float2(t * 0.6, t * 0.4)) - 0.5, noise(q * 9.0 + float2(7.3 - t * 0.5, t * 0.7)) - 0.5);
    d += 0.15 * float2(sin(q.y * 40.0 + t * 2.0), cos(q.x * 34.0 + t * 1.7));
    return half4(picture(uv + d * 0.012 * uParams.x).rgb, 1.0);
}
"#;

/// Hot air: fine distortion rising through the picture. uParams: strength, speed.
const HEAT_HAZE: &str = r#"
half4 main(float2 coord) {
    float2 uv = coord / iResolution.xy;
    float t = iTime * uParams.y;
    float dx = (noise(float2(uv.x * 30.0, uv.y * 60.0 + t * 3.0)) - 0.5) * 0.008 * uParams.x;
    float dy = (noise(float2(uv.x * 25.0 + 4.0, uv.y * 50.0 + t * 2.5)) - 0.5) * 0.006 * uParams.x;
    return half4(picture(uv + float2(dx, dy)).rgb, 1.0);
}
"#;

/// Mist drifting across, thicker toward the bottom. uParams: density, speed; uColor: the mist.
const FOG: &str = r#"
half4 main(float2 coord) {
    float2 uv = coord / iResolution.xy;
    float t = iTime * uParams.y;
    half4 c = picture(uv);
    float f = fbm(float2(uv.x * 2.5 + t * 0.05, uv.y * 4.0 + t * 0.012));
    f = smoothstep(0.25, 0.85, f + (uv.y - 0.5) * 0.5);
    return half4(mix(c.rgb, uColor.rgb, clamp(f * uParams.x, 0.0, 0.9)), 1.0);
}
"#;

/// Beams of light fanning out from a point. uParams: strength, x, y (0..1); uColor: the light.
const LIGHT_RAYS: &str = r#"
half4 main(float2 coord) {
    float2 uv = coord / iResolution.xy;
    half4 c = picture(uv);
    float2 p = (uv - uParams.yz) * float2(iResolution.x / iResolution.y, 1.0);
    float angle = atan(p.x, p.y);
    float dist = length(p);
    float beams = noise(float2(angle * 7.0 + iTime * 0.08, 1.0)) * 0.6 + noise(float2(angle * 19.0 - iTime * 0.05, 5.0)) * 0.4;
    beams = smoothstep(0.35, 0.9, beams);
    float glow = beams * exp(-dist * 1.4) + exp(-dist * 5.0) * 0.6;
    return half4(c.rgb + uColor.rgb * glow * uParams.x * 0.7, 1.0);
}
"#;

/// Bursts of digital interference: bands jump sideways and the colours split.
/// uParams: strength, rate.
const GLITCH: &str = r#"
half4 main(float2 coord) {
    float2 uv = coord / iResolution.xy;
    float tick = floor(iTime * 8.0 * uParams.y);
    float on = step(0.72, hash(float2(tick, 3.0)));
    float band = floor(uv.y * 24.0);
    float shift = (hash(float2(band, tick)) - 0.5) * 0.08 * uParams.x * on * step(0.6, hash(float2(band + 9.0, tick)));
    float split = 0.006 * uParams.x * on;
    half4 r = picture(uv + float2(shift + split, 0.0));
    half4 g = picture(uv + float2(shift, 0.0));
    half4 b = picture(uv + float2(shift - split, 0.0));
    return half4(r.r, g.g, b.b, 1.0);
}
"#;

/// The names an effect can be asked for by, with its SkSL body.
pub const ALL: &[(&str, &str)] = &[("Ripple", RIPPLE), ("HeatHaze", HEAT_HAZE), ("Fog", FOG), ("LightRays", LIGHT_RAYS), ("Glitch", GLITCH)];

pub fn shader(name: &str) -> Option<Shader> {
    let (_, body) = ALL.iter().find(|(known, _)| *known == name)?;
    Some(Shader::sksl(format!("{HEADER}{body}")))
}

/// Frosted glass over whatever is already drawn beneath the panel.
/// uGlass: blur in pixels, corner radius, how much the rim bends the view, opacity.
/// uTint: colour and how much of it.
const GLASS: &str = r#"
uniform float3 iResolution;
uniform float iTime;
uniform float4 uGlass;
uniform float4 uTint;
uniform shader uBackdrop;

float panel(float2 p, float2 half_size, float r) {
    float2 d = abs(p) - half_size + r;
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - r;
}
half4 main(float2 coord) {
    float2 size = iResolution.xy;
    float2 p = coord - size * 0.5;
    float r = min(uGlass.y, min(size.x, size.y) * 0.5);
    float d = panel(p, size * 0.5, r);
    float inside = clamp(0.5 - d, 0.0, 1.0);
    // The rim bends the view like the edge of a thick pane.
    float rim = smoothstep(-max(r, 12.0), 0.0, d);
    float2 bent = coord - normalize(p + 0.0001) * rim * rim * uGlass.z * 60.0;
    half4 sum = half4(0.0);
    for (int i = 0; i < 40; i++) {
        float a = float(i) * 2.39996;
        float far = sqrt((float(i) + 0.5) / 40.0) * uGlass.x;
        sum += uBackdrop.eval(bent + float2(cos(a), sin(a)) * far);
    }
    half4 under = sum / 40.0;
    half3 colour = mix(under.rgb, half3(uTint.rgb) * under.a, half(uTint.a));
    // A soft light along the top edge and a faint line all round.
    float edge = smoothstep(-2.5, -0.5, d);
    colour += half3(1.0) * half((0.22 * edge + 0.10 * rim * clamp(-p.y / (size.y * 0.5), 0.0, 1.0)) * under.a);
    // Where nothing can be read from underneath, the panel is its tint alone.
    half4 pane = half4(colour, under.a) + half4(half3(uTint.rgb) * half(uTint.a), half(uTint.a)) * (1.0 - under.a);
    return pane * half(inside * uGlass.w);
}
"#;

/// A magnifying lens over whatever is already drawn beneath it.
/// uGlass: zoom, rim width in pixels, unused, opacity.
const LENS: &str = r#"
uniform float3 iResolution;
uniform float iTime;
uniform float4 uGlass;
uniform float4 uTint;
uniform shader uBackdrop;

half4 main(float2 coord) {
    float2 size = iResolution.xy;
    float2 p = coord - size * 0.5;
    float radius = min(size.x, size.y) * 0.5;
    float far = length(p) / radius;
    float inside = clamp((1.0 - far) * radius, 0.0, 1.0);
    // Straight magnification in the middle, squeezed toward the rim.
    float bend = mix(1.0 / max(uGlass.x, 0.05), 1.0, pow(clamp(far, 0.0, 1.0), 4.0));
    half4 under = uBackdrop.eval(size * 0.5 + p * bend);
    float rim = smoothstep(1.0 - uGlass.y / radius, 1.0, far);
    half3 colour = mix(under.rgb, half3(uTint.rgb), half(rim * uTint.a));
    colour += half3(0.25) * half(smoothstep(0.5, 0.0, length(p / radius + float2(0.35, 0.4))));
    return half4(colour * half(max(under.a, rim)), half(max(under.a, rim))) * half(inside * uGlass.w);
}
"#;

/// The shader of a layer that reads what is beneath it: `glass` or `lens`.
pub fn backdrop(name: &str) -> Shader {
    Shader::sksl(if name == "lens" { LENS } else { GLASS })
}
