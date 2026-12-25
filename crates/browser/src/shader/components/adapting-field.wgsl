// The eye adapts to the light falling on the scene, pooled over its adapting
// field, times one reflectance for the whole view: the view's mean luminance
// against its mean light. Compromise: real adaptation follows bright and dark
// surfaces locally, but one value leaves no halos at albedo edges such as
// coasts and snow beside water.

// Texels along each axis of the illumination sampled over the view and of the
// adapting field blurred from it; adapting_field.rs mirrors them. The field's
// Gaussian spans 9 illumination texels vertically and 5 across a 16:9 view,
// so one sample carries at most about 1% of the field's weight.
const ILLUMINATION_TEXELS: u32 = 32u;
const ADAPTING_FIELD_TEXELS: u32 = 32u;

// Radius of the adapting field in visual angle: CIE 159:2004's background,
// which reaches about 10° beyond the proximal field, itself about 2° beyond
// the 2° stimulus.
const ADAPTING_FIELD_RADIUS_DEGREES: f32 = 13.0;
// A compromise: the view's height is taken to subtend 23°, 1080 CSS pixels at
// the CSS reference pixel's 0.0213°, which is a full-HD desktop monitor at
// arm's length. The real angle depends on the display and the viewer.
const VIEW_HEIGHT_DEGREES: f32 = 23.0;

@group(0) @binding(7)
var adapting_field: texture_2d<f32>;

// Light as the adapting field holds it: stops of its
// luminance, in scene light, then its colour at unit luminance. The eye
// adapts no further than full dark adaptation, so darker light counts as
// that bound. Light without luminance takes the display's white.
fn adapting_light(light: vec3<f32>) -> vec4<f32> {
    let luminance = dot(light, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(
        log2(max(luminance, night_trial_darkest_light())),
        select(vec3<f32>(1.0), light / luminance, luminance > 0.0),
    );
}

// The adapting field's `part` at `css_position_px`: 0 is the view's reflectance
// and the adapting white, 1 the eye's state, 2 the air's veil.
fn sampled_field(css_position_px: vec2<f32>, part: u32) -> vec4<f32> {
    let css_view_height_px = scene.css_view_height_px;
    let css_view_px = vec2<f32>(
        css_view_height_px * scene.camera_and_view_m.z / scene.camera_and_view_m.w,
        css_view_height_px,
    );
    let last = ADAPTING_FIELD_TEXELS - 1u;
    let texel = clamp(
        css_position_px / css_view_px * f32(ADAPTING_FIELD_TEXELS) - 0.5,
        vec2<f32>(0.0),
        vec2<f32>(f32(last)),
    );
    let origin = vec2<u32>(texel);
    let next = min(origin + 1u, vec2<u32>(last));
    let blend = texel - vec2<f32>(origin);
    let corner = vec2<u32>(part * ADAPTING_FIELD_TEXELS, 0u);
    return mix(
        mix(
            textureLoad(adapting_field, corner + origin, 0),
            textureLoad(adapting_field, corner + vec2<u32>(next.x, origin.y), 0),
            blend.x,
        ),
        mix(
            textureLoad(adapting_field, corner + vec2<u32>(origin.x, next.y), 0),
            textureLoad(adapting_field, corner + next, 0),
            blend.x,
        ),
        blend.y,
    );
}

// The eye's adaptation at `css_position_px`, to the field there.
fn field_adaptation(css_position_px: vec2<f32>) -> EyeAdaptation {
    let field = sampled_field(css_position_px, 0u);
    return EyeAdaptation(field.gba, field.r, sampled_field(css_position_px, 1u));
}

// `color` at sea level as the camera sees it at `css_position_px`.
fn seen_through_air(color: vec3<f32>, css_position_px: vec2<f32>) -> vec3<f32> {
    let veil = sampled_field(css_position_px, 2u);
    return color * veil.a + veil.rgb;
}
