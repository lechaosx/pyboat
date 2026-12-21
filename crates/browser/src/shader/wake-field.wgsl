// Draws the boats' wake ribbons into the wake field: the shares of the
// water's surface their dense foam and thin film cover. A ribbon drawn over
// another passes the white water beneath it as it passes the water's light.
// Compromise: film over film adds up and saturates at full cover.

// The share of the water's light a film of foam hides, as `WAKE_FILM_HIDING`
// in wake.wgsl. Keep synchronized.
const WAKE_FILM_HIDING: f32 = 0.328;
// Foam gathers on the lines where eddies reaching the surface meet: the
// zero lines of noise summed over octaves of cells, the largest this long
// along the track and across it, streaked by the wake's shear. A named trick
// for its look.
const WAKE_CELL_M: vec2<f32> = vec2<f32>(0.45, 0.2);
const WAKE_OCTAVES: u32 = 5u;
const WAKE_OCTAVE_GAIN: f32 = 0.75;
// The eddies turn the net's cells by up to this share of the largest cell
// as they widen the foam. A named trick for its look.
const WAKE_SWIRL: f32 = 0.35;
// The film thins toward the edges of the strands it lies in, so they fade
// rather than end: this share of the cover has soft edges, as if this share
// of the net's variance were spread within the texel, once the film is all
// of the cover. A named trick for its look.
const WAKE_FRINGED_SHARE: f32 = 0.7;
const WAKE_FRINGE: f32 = 0.7;

struct WakeVertex {
    @location(0) clip: vec2<f32>,
    @location(1) lateral_m: f32,
    @location(2) along_m: f32,
    @location(3) band_m: vec2<f32>,
    @location(4) band_shares: vec2<f32>,
    @location(5) strip_half_m: f32,
    @location(6) strip_shares: vec2<f32>,
    @location(7) spread: f32,
    @location(8) texel_m: f32,
};

struct WakeVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) lateral_m: f32,
    @location(1) along_m: f32,
    @location(2) band_m: vec2<f32>,
    @location(3) band_shares: vec2<f32>,
    @location(4) strip_half_m: f32,
    @location(5) strip_shares: vec2<f32>,
    @location(6) spread: f32,
    @location(7) texel_m: f32,
};

@vertex
fn vertex_wake(input: WakeVertex) -> WakeVarying {
    return WakeVarying(
        vec4<f32>(input.clip, 0.0, 1.0),
        input.lateral_m,
        input.along_m,
        input.band_m,
        input.band_shares,
        input.strip_half_m,
        input.strip_shares,
        input.spread,
        input.texel_m,
    );
}

// The share a patch `width` wide about `centre` covers at `x`: solid, its
// edges blurred by a normal spread `blur`, which keeps its width. A patch
// narrower than a texel widens to it and covers it in part.
fn wake_profile(x: f32, centre: f32, width: f32, blur: f32, texel_m: f32) -> f32 {
    let half = 0.5 * max(width, texel_m);
    let scale = 0.70710678 / blur;
    return width / (2.0 * half) * 0.5
        * (wake_erf((x - centre + half) * scale) - wake_erf((x - centre - half) * scale));
}

// A uniform value in (0, 1) for a cell.
fn wake_hash(cell: vec2<i32>, octave: u32) -> f32 {
    var h = (bitcast<u32>(cell.x) * 0x8da6b343u) ^ (bitcast<u32>(cell.y) * 0xd8163841u)
        ^ (octave * 0xcb1ab31fu);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    return (f32(h >> 9u) + 0.5) / 8388608.0;
}

// Value noise over cells of normal values, scaled to unit variance at every
// point by the variance its interpolation weights leave, so it is normal
// everywhere, with its gradient in cells.
fn wake_unit_noise(p: vec2<f32>, octave: u32) -> vec3<f32> {
    let cell = floor(p);
    let f = p - cell;
    let w = f * f * (3.0 - 2.0 * f);
    let dw = 6.0 * f * (1.0 - f);
    let c = vec2<i32>(cell);
    let a = wake_normal(c, octave);
    let b = wake_normal(c + vec2<i32>(1, 0), octave);
    let d = wake_normal(c + vec2<i32>(0, 1), octave);
    let e = wake_normal(c + vec2<i32>(1, 1), octave);
    let weights = vec4<f32>((1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y);
    let value = dot(weights, vec4<f32>(a, b, d, e));
    let gradient = dw * vec2<f32>(
        (b - a) + (a - b - d + e) * w.y,
        (d - a) + (a - b - d + e) * w.x,
    );
    // The normalization varies far less than the value; its gradient is
    // left out.
    return vec3<f32>(value, gradient) * inverseSqrt(dot(weights, weights));
}

// A standard normal value for a cell.
fn wake_normal(cell: vec2<i32>, octave: u32) -> f32 {
    return 1.41421356 * wake_erfinv(2.0 * wake_hash(cell, octave) - 1.0);
}

// erf(x) by Abramowitz and Stegun's 7.1.26, within 1.5e-7.
fn wake_erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.3275911 * abs(x));
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741
        + t * (-1.453152027 + t * 1.061405429))));
    return sign(x) * (1.0 - poly * exp(-x * x));
}

// erf⁻¹(x) for |x| < 1 by Giles's (2010) single-precision approximation.
fn wake_erfinv(x: f32) -> f32 {
    var w = -log((1.0 - x) * (1.0 + x));
    var p: f32;
    if w < 5.0 {
        w -= 2.5;
        p = 2.81022636e-08;
        p = 3.43273939e-07 + p * w;
        p = -3.5233877e-06 + p * w;
        p = -4.39150654e-06 + p * w;
        p = 0.00021858087 + p * w;
        p = -0.00125372503 + p * w;
        p = -0.00417768164 + p * w;
        p = 0.246640727 + p * w;
        p = 1.50140941 + p * w;
    } else {
        w = sqrt(w) - 3.0;
        p = -0.000200214257;
        p = 0.000100950558 + p * w;
        p = 0.00134934322 + p * w;
        p = -0.00367342844 + p * w;
        p = 0.00573950773 + p * w;
        p = -0.0076224613 + p * w;
        p = 0.00943887047 + p * w;
        p = 1.00167406 + p * w;
        p = 2.83297682 + p * w;
    }
    return p * x;
}

// The share of a texel whose noise lies within ±`q`, its noise `z` blurred
// by a normal spread `blur` it does not resolve.
fn wake_within(q: f32, z: f32, blur: f32) -> f32 {
    let scale = 0.70710678 / blur;
    return 0.5 * (wake_erf((q - z) * scale) - wake_erf((-q - z) * scale));
}

// The share of a texel covered at noise `z` by foam covering `share` of the
// water, a share `fringed` of it with soft edges as if `fringe` of the net's
// variance were spread within the texel, and all of it spread by `texel`,
// the noise's variance within the texel. Each part keeps the share.
fn wake_net(share: f32, z: f32, texel: f32, fringed: f32, fringe: f32) -> f32 {
    let q = 1.41421356 * wake_erfinv(min(share, 0.999999));
    let soft = max(texel, fringe);
    return mix(
        wake_within(q, z * sqrt(1.0 - texel), sqrt(max(texel, 1.0e-6))),
        wake_within(q, z * sqrt(1.0 - soft), sqrt(max(soft, 1.0e-6))),
        fringed,
    );
}

@fragment
fn fragment_wake(input: WakeVarying) -> @location(0) vec4<f32> {
    let texel_m = input.texel_m;
    // A wedge-shaped bow as blunt as a dinghy's breaks unsteadily
    // (Delhommeau et al. 2009, J. Fluid Mech. 620), so the white water it
    // sheds comes in patches: the band widens and narrows along the track
    // about its mean width, max(0, 1 + 1.2 n)/1.136 for normal n having mean
    // one. A named trick: the patches' length and contrast are chosen for
    // their look. Keep synchronized with the band's reach in wake.rs.
    let unsteady = max(1.0 + 1.2 * wake_unit_noise(vec2<f32>(input.along_m / WAKE_CELL_M.x, 0.5), 9u).x, 0.0) / 1.136;
    let band_width_m = input.band_m.y * unsteady;
    // The eddies that widen the white water spread it: spreading a patch
    // evenly to `spread` times its width adds the variance (1 − 1/spread²)
    // w²/12 to it, which blurs its edges by that much, and the texel's own
    // box adds texel²/12.
    let spread = input.spread;
    let spreading = (1.0 - 1.0 / (spread * spread)) / 12.0;
    let band = input.band_shares * wake_profile(
        abs(input.lateral_m),
        input.band_m.x + 0.5 * max(band_width_m, texel_m),
        band_width_m,
        sqrt(spreading * band_width_m * band_width_m + texel_m * texel_m / 12.0),
        texel_m,
    );
    let strip_width_m = 2.0 * input.strip_half_m;
    let strip = input.strip_shares * wake_profile(
        input.lateral_m,
        0.0,
        strip_width_m,
        sqrt(spreading * strip_width_m * strip_width_m + texel_m * texel_m / 12.0),
        texel_m,
    );
    let band_cover = band.x + band.y;
    let strip_cover = strip.x + strip.y;
    let cover = 1.0 - (1.0 - band_cover) * (1.0 - strip_cover);
    let dense = 1.0 - (1.0 - band.x) * (1.0 - strip.x);
    // Foam covers the water where normal noise z lies within ±q of zero,
    // q = √2 erf⁻¹(share) holding the share: fresh foam is a solid sheet,
    // and as it ages it narrows to a net along the noise's zero lines, its
    // dense foam at the middle of each strand and the film it leaves at the
    // strand's edges. The net widens with the foam and the eddies swirl it
    // as they spread it.
    let p = vec2<f32>(input.along_m, input.lateral_m / spread) / WAKE_CELL_M;
    let eddy = wake_unit_noise(0.5 * p + vec2<f32>(31.7, 11.3), 7u);
    let warped = p + WAKE_SWIRL * (1.0 - 1.0 / spread) * vec2<f32>(eddy.z, -eddy.y);
    var sum = 0.0;
    var resolved = 0.0;
    var gain = 1.0;
    var frequency = 1.0;
    for (var octave = 0u; octave < WAKE_OCTAVES; octave++) {
        // Octaves whose cells span under about two texels go unresolved.
        let cell_m = WAKE_CELL_M.y * spread / frequency;
        let weight = gain * smoothstep(1.0, 3.0, cell_m / texel_m);
        if weight > 0.0 {
            let offset = vec2<f32>(17.1, 5.3) * f32(octave);
            sum += weight * wake_unit_noise(frequency * warped + offset, octave).x;
            resolved += weight * weight;
        }
        gain *= WAKE_OCTAVE_GAIN;
        frequency *= 2.1;
    }
    // Octaves the field cannot resolve are left out and the rest keep unit
    // variance; the noise's spread within the texel acts as normal noise
    // taking over the variance it gives up, so the expected cover stays the
    // share at every scale.
    let z = select(0.0, sum * inverseSqrt(max(resolved, 1.0e-12)), resolved > 0.0);
    let within_texel = select(1.0, min(fwidth(z) * fwidth(z) / 12.0, 1.0), resolved > 0.0);
    let fringe = WAKE_FRINGE * (cover - dense) / max(cover, 1.0e-6);
    let dense_net = wake_net(dense, z, within_texel, WAKE_FRINGED_SHARE, fringe);
    let film_net = max(wake_net(cover, z, within_texel, WAKE_FRINGED_SHARE, fringe) - dense_net, 0.0);
    return vec4<f32>(dense_net, film_net, 0.0, dense_net + WAKE_FILM_HIDING * film_net);
}
