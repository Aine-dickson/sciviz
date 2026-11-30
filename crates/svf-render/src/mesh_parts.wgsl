// The part path (appended to mesh.wgsl, whose camera, VertexOutput and fs_main it shares): each vertex carries the
// index of its part, and the part's map, normal matrix, colour and opacity come from a table written each frame.

struct PartData {
    rows: array<vec4<f32>, 3>,
    normal_rows: array<vec4<f32>, 3>,
    // rgb in linear light; w = 1 when it replaces the vertex colour.
    colour: vec4<f32>,
    // x: opacity.
    opacity: vec4<f32>,
};

@group(1) @binding(0)
var<storage, read> part_data: array<PartData>;

struct PartVertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) part: u32,
};

@vertex
fn vs_parts(input: PartVertexInput) -> VertexOutput {
    let d = part_data[input.part];
    let p = vec4<f32>(input.position, 1.0);
    let world = vec3<f32>(dot(d.rows[0], p), dot(d.rows[1], p), dot(d.rows[2], p));
    let n = vec3<f32>(dot(d.normal_rows[0].xyz, input.normal), dot(d.normal_rows[1].xyz, input.normal), dot(d.normal_rows[2].xyz, input.normal));
    var output: VertexOutput;
    output.clip_position = camera.view_projection * vec4<f32>(world, 1.0);
    output.color = vec4<f32>(select(input.color.rgb, d.colour.rgb, d.colour.w > 0.5), d.opacity.x);
    output.world_position = world;
    output.normal = n;
    return output;
}
