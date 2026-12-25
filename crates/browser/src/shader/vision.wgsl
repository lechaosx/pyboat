// Ward-Larson et al. (1997), R(L_A) in cycles/degree; current visible
// luminance is pooled over an approximate one-degree footprint. This steady
// fit supplies instantaneous acuity; the independent incident-light history
// supplies temporal sensitivity. The angular display assumption is shared
// with adapting-field.wgsl.
override APPLY_ACUITY: bool = true;
// The first blurred level halves the output's pixels, not the scene's, which
// can be coarser, so boats blur alike over any scene.
override FIRST_VISION_MIP: bool = false;
// The scene, or for the blurred levels after the first the one before.
@group(1) @binding(0) var vision_color: texture_2d<f32>;
@group(1) @binding(1) var vision_aux: texture_2d<f32>;
@group(1) @binding(2) var vision_sampler: sampler;
@group(1) @binding(3) var<uniform> output_size: vec2<f32>;
@group(1) @binding(4) var blurred_color: texture_2d<f32>;
@group(1) @binding(5) var blurred_aux: texture_2d<f32>;
// The picture of the boats, and of any birds, over the window it covers,
// premultiplied by its coverage.
@group(2) @binding(0) var boat_color: texture_2d<f32>;
@group(2) @binding(1) var<uniform> boat_target: BoatTarget;
@group(2) @binding(2) var boat_aux: texture_2d<f32>;
// The picture of the clouds below the camera, over the whole view and coarser
// than the scene, premultiplied by its coverage.
@group(3) @binding(0) var cloud_color: texture_2d<f32>;
@group(3) @binding(1) var cloud_aux: texture_2d<f32>;
struct VisionVertex { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vision_vertex(@builtin(vertex_index) index:u32)->VisionVertex {
 let uv=vec2<f32>(f32((index<<1u)&2u),f32(index&2u));
 return VisionVertex(vec4<f32>(uv*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),0.0,1.0),uv);
}
struct VisionMip { @location(0) color:vec4<f32>, @location(1) auxiliary:vec4<f32> };

fn peak_response(color: vec3<f32>) -> f32 {
    let peak = max(color.r, max(color.g, color.b));
    return daylight_response(peak * SCENE_LUMINANCE_CD_M2);
}

struct BoatTarget {
    clip_scale_offset: vec4<f32>,
    origin_and_size_px: vec4<f32>,
};

// The light of what covers the scene and its luminance, each premultiplied by
// the coverage in `color.a`.
struct CoverLight {
    color: vec4<f32>,
    auxiliary: vec4<f32>,
};

fn boats_at(uv: vec2<f32>) -> CoverLight {
    let window = boat_target.origin_and_size_px;
    if window.z == 0.0 {
        return CoverLight(vec4<f32>(0.0), vec4<f32>(0.0));
    }
    let window_uv = uv * boat_target.clip_scale_offset.xy - window.xy / window.zw;
    if any(window_uv <= vec2<f32>(0.0)) || any(window_uv >= vec2<f32>(1.0)) {
        return CoverLight(vec4<f32>(0.0), vec4<f32>(0.0));
    }
    return CoverLight(
        textureSampleLevel(boat_color, vision_sampler, window_uv, 0.0),
        vec4<f32>(textureSampleLevel(boat_aux, vision_sampler, window_uv, 0.0).rg, 0.0, 0.0),
    );
}

fn boats_at_pixel(position: vec2<f32>) -> CoverLight {
    let cell = vec2<i32>(floor(position - boat_target.origin_and_size_px.xy));
    if any(cell < vec2<i32>(0)) || any(cell >= vec2<i32>(textureDimensions(boat_color))) {
        return CoverLight(vec4<f32>(0.0), vec4<f32>(0.0));
    }
    return CoverLight(
        textureLoad(boat_color, cell, 0),
        vec4<f32>(textureLoad(boat_aux, cell, 0).rg, 0.0, 0.0),
    );
}

fn below_clouds(boats: CoverLight, uv: vec2<f32>) -> CoverLight {
    // One empty texel stands for no clouds.
    if textureDimensions(cloud_color).x == 1u {
        return boats;
    }
    let clouds = textureSampleLevel(cloud_color, vision_sampler, uv, 0.0);
    let luminance = textureSampleLevel(cloud_aux, vision_sampler, uv, 0.0);
    return CoverLight(clouds + (1.0 - clouds.a) * boats.color, luminance + (1.0 - clouds.a) * boats.auxiliary);
}

// Adds a share `weight` of the colour and response at `uv` to `sum`'s colour,
// and of the cover's part of its luminance to `sum`'s other half.
fn add_mip_tap(sum: ptr<function, VisionMip>, coverage: ptr<function, f32>, color: vec4<f32>, uv: vec2<f32>, weight: f32) {
    if FIRST_VISION_MIP {
        let cover = below_clouds(boats_at(uv), uv);
        let mixed = color.rgb * (1.0 - cover.color.a) + cover.color.rgb;
        (*sum).color += weight * vec4<f32>(mixed, peak_response(mixed));
        (*sum).auxiliary += weight * cover.auxiliary;
        *coverage += weight * cover.color.a;
    } else {
        (*sum).color += weight * color;
    }
}
@fragment fn vision_downsample(input:VisionVertex)->VisionMip {
 var source=textureDimensions(vision_color);
 if FIRST_VISION_MIP {source=vec2<u32>(output_size);}
 var mip=VisionMip(vec4<f32>(0.0),vec4<f32>(0.0));
 var coverage=0.0;
 if all(source%vec2<u32>(2u)==vec2<u32>(0u)) {
  // Bilinear taps at ±3/4 texel give a centered [1, 3, 3, 1]/8 kernel
  // along each axis. Overlap shares each detail between neighboring mip
  // cells, so its center can follow the source.
  let d=0.75/vec2<f32>(source);
  for(var tap=0u;tap<4u;tap++) {
   let uv=input.uv+d*(2.0*vec2<f32>(f32(tap&1u),f32(tap>>1u))-1.0);
   add_mip_tap(&mip,&coverage,textureSampleLevel(vision_color,vision_sampler,uv,0.0),uv,0.25);
  }
  mip.auxiliary+=(1.0-coverage)*textureSampleLevel(vision_aux,vision_sampler,input.uv,0.0);
  return mip;
 }
 // Odd mip extents require area weights; a center bilinear sample can
 // entirely miss a bright outer texel at a 3-to-1 reduction.
 let destination=max(source/2u,vec2<u32>(1u));
 let cell=vec2<u32>(input.position.xy);
 let low=vec2<f32>(cell)*vec2<f32>(source)/vec2<f32>(destination);
 let high=vec2<f32>(cell+1u)*vec2<f32>(source)/vec2<f32>(destination);
 let area=(high.x-low.x)*(high.y-low.y);
 let origin=vec2<u32>(floor(low));
 var auxiliary=vec4<f32>(0.0);
 for(var y=0u;y<3u;y++) {for(var x=0u;x<3u;x++) {
  let sample_cell=origin+vec2<u32>(x,y);
  let overlap=max(vec2<f32>(0.0),min(high,vec2<f32>(sample_cell+1u))-max(low,vec2<f32>(sample_cell)));
  let weight=overlap.x*overlap.y/area;
  if weight>0.0 {
   let uv=(vec2<f32>(sample_cell)+0.5)/vec2<f32>(source);
   add_mip_tap(&mip,&coverage,textureSampleLevel(vision_color,vision_sampler,uv,0.0),uv,weight);
   auxiliary+=weight*textureSampleLevel(vision_aux,vision_sampler,uv,0.0);
  }
 }}
 mip.auxiliary+=(1.0-coverage)*auxiliary;
 return mip;
}
// `sharp` is the picture at the pixel, which stands for level 0.
fn sample_blurred_color(sharp:vec3<f32>,uv:vec2<f32>,level:f32)->vec4<f32> {
 if level==0.0 {return vec4<f32>(sharp,peak_response(sharp));}
 let mip=min(u32(level),textureNumLevels(blurred_color))-1u;
 let size=vec2<f32>(textureDimensions(blurred_color,mip));
 let position=uv*size;
 let cell=floor(position);
 let t=position-cell;
 // The quadratic B-spline's three weights reconstruct with continuous
 // slopes and a constant second moment. Pair the first two via bilinear taps.
 let first=0.5*(1.0-t)*(1.0-t);
 let last=0.5*t*t;
 let a=(cell+0.5-first/(1.0-last))/size;
 let b=(cell+1.5)/size;
 let top=mix(textureSampleLevel(blurred_color,vision_sampler,a,f32(mip)),
  textureSampleLevel(blurred_color,vision_sampler,vec2<f32>(b.x,a.y),f32(mip)),last.x);
 let bottom=mix(textureSampleLevel(blurred_color,vision_sampler,vec2<f32>(a.x,b.y),f32(mip)),
  textureSampleLevel(blurred_color,vision_sampler,b,f32(mip)),last.x);
 return mix(top,bottom,last.y);
}
// The luminance over 2^`level` pixels; `sharp` as in `sample_blurred_color`.
fn sample_blurred_luminance(sharp:vec2<f32>,uv:vec2<f32>,level:f32)->vec2<f32> {
 if level==0.0 {return sharp;}
 return textureSampleLevel(blurred_aux,vision_sampler,uv,level-1.0).rg;
}
// Pools over the pixels that `rate` spans.
fn sample_rate_color(sharp:vec3<f32>,uv:vec2<f32>,rate:f32)->vec3<f32> {
 if rate<=1.0 {return sharp;}
 let spacing=exp2(floor(log2(rate)));
 let variance=mix(select(0.25*spacing*spacing,0.0,spacing==1.0),spacing*spacing,rate/spacing-1.0);
 // Use the box pyramid's mean per-axis variance across pixel phases.
 // At spacing s>=2, the binomial pyramid and quadratic reconstruction
 // contribute (s²-1)/4 and s²/4 respectively with exact 2:1 reductions.
 let level=max(0.0,floor(0.5*log2(2.0*variance+0.5)));
 let squared_spacing=exp2(2.0*level);
 let low=select(0.5*squared_spacing-0.25,0.0,level==0.0);
 let high=2.0*squared_spacing-0.25;
 let blend=clamp((variance-low)/(high-low),0.0,1.0);
 let pooled=mix(sample_blurred_color(sharp,uv,level),sample_blurred_color(sharp,uv,level+1.0),blend);
 // Acuity pools a bounded receptor response before the virtual daylight
 // inverse. Pooling intensity after that inverse would let one saturated
 // source dominate an otherwise dark neighborhood. Linear RGB retains the
 // hue of a single source and the shared HDR stimulus across composition.
 let peak=max(pooled.r,max(pooled.g,pooled.b));
 if peak<=0.0 {return vec3<f32>(0.0);}
 let inverse=daylight_inverse(min(pooled.a,daylight_response(65504.0*SCENE_LUMINANCE_CD_M2)))
    / SCENE_LUMINANCE_CD_M2;
 return pooled.rgb*min(1.0,inverse/peak);
}
@fragment fn vision_finish(input:VisionVertex)->@location(0) vec4<f32> {
 let size=output_size;
 let cover=below_clouds(boats_at_pixel(input.position.xy),input.uv);
 let current=(1.0-cover.color.a)*textureSampleLevel(vision_aux,vision_sampler,input.uv,0.0).rg+cover.auxiliary.rg;
 let degree_pixels=size.y/VIEW_HEIGHT_DEGREES;
 let level=floor(log2(max(degree_pixels,1.0)));
 let blend=clamp(degree_pixels/exp2(level)-1.0,0.0,1.0);
 let pooled=mix(sample_blurred_luminance(current,input.uv,level),
  sample_blurred_luminance(current,input.uv,level+1.0),blend);
 let luminance=pooled.r+32768.0*pooled.g;
 var acuity=17.25*atan(1.4*log(max(luminance,1e-30))/log(10.0)+0.35)+25.72;
 if NIGHT_TRIAL {acuity=max(acuity,NIGHT_TRIAL_ACUITY);}
 // The fit reaches zero below its measured range. Such a signal has no
 // resolvable detail; allow enough nominal width to reach the coarsest
 // color level after converting the footprint.
 // The local acuity estimate describes the neighborhood supplying its
 // luminance. When it cannot resolve detail, its angular support bounds the
 // pooling radius. More distant highlights don't enter a dark neighborhood.
 let largest_rate=max(1.0,degree_pixels);
 var rate=largest_rate;
 if acuity>0.0 {rate=min(largest_rate,max(1.0,sqrt(2.0)*degree_pixels/acuity));}
 if !APPLY_ACUITY {rate=1.0;}
 let scene_color=textureSampleLevel(vision_color,vision_sampler,input.uv,0.0).rgb;
 let sharp=(1.0-cover.color.a)*scene_color+cover.color.rgb;
 let color=sample_rate_color(sharp,input.uv,rate);
 let css_height=scene.css_view_height_px;
 let css=vec2<f32>(css_height*size.x/size.y,css_height)*input.uv;
 let current_luminance=current.r+32768.0*current.g;
 let adaptation=field_adaptation(css);
 // The monochrome grain uses a neutral, photopic-equivalent photon budget;
 // the spectral approximation affects noise, not the rod/cone color response.
 let receptor_response=eye_response(vec2<f32>(current_luminance),eye_sigmas(viewed_background(adaptation)),receptor_amplitudes(adaptation.state));
 var rod_fraction=0.0;
 if receptor_response.x+receptor_response.y>0.0 {rod_fraction=receptor_response.x/(receptor_response.x+receptor_response.y);}
 let amplitude=vision_noise_amplitude(rod_fraction,current_luminance/SCENE_LUMINANCE_CD_M2);
 let noise=vision_noise(css,scene.exposure_and_output.w);
 let exposed=max(color*(1.0+amplitude*noise),vec3<f32>(0.0));
 var toned=tone_map_exposed_color(exposed);
 if BRIGHT_TRIAL {toned=bright_trial_tone_map(exposed,adaptation);}
 if scene.exposure_and_output.z<=0.0 {return vec4<f32>(dithered_srgb(toned,input.position.xy),1.0);}
 return vec4<f32>(encode_display_color(toned),1.0);
}
// The SDR output is an 8-bit view without sRGB conversion: this encodes sRGB
// and adds triangular-PDF dither of one 8-bit step before the view quantizes
// (Lipshitz, Wannamaker and Vanderkooy 1992). The error's mean and variance
// stay independent of the signal, so gradients lose their bands without noise
// that follows them. Roberts' R2 lattice (2018) is a fixed high-frequency
// screen pattern, reshaped by the inverse triangular CDF. The amplitude tapers
// within one step of black and white so both stay exact. HDR output takes no
// dither: its half-float steps lie below what a display shows.
fn dithered_srgb(color:vec3<f32>,pixel:vec2<f32>)->vec3<f32> {
 let t=2.0*fract(dot(floor(pixel),vec2<f32>(0.7548776662,0.5698402910)))-1.0;
 let offset=sign(t)*(1.0-sqrt(1.0-abs(t)))/255.0;
 let encoded=select(1.055*pow(color,vec3<f32>(1.0/2.4))-0.055,12.92*color,color<=vec3<f32>(0.0031308));
 return encoded+offset*saturate(min(encoded,1.0-encoded)*255.0);
}
