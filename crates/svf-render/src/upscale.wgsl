// Stretches the part of a texture the scene was drawn into (its top-left corner, `uv_max` of it) over the whole target.
// Used for dynamic resolution: the scene is drawn at a fraction of the size, then enlarged here; the overlay (labels,
// key, caption) is drawn afterwards at full size so text stays sharp.

struct Region {
    // The fraction of the texture, from its top-left corner, that holds the picture.
    uv_max: vec2<f32>,
    // Half a texel, in uv: the picture's own edge pixels are the limit of the sampling, so nothing from beyond it bleeds in.
    half_texel: vec2<f32>,
}

@group(0) @binding(0) var<uniform> region: Region;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    // One triangle that covers the screen: (0,0), (2,0), (0,2).
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: VertexOutput;
    out.position = vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
    // Screen v runs downward from the top; clip y runs upward.
    out.uv = vec2<f32>(corner.x, 1.0 - corner.y);
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = clamp(input.uv * region.uv_max, region.half_texel, region.uv_max - region.half_texel);
    return textureSampleLevel(source, source_sampler, uv, 0.0);
}
