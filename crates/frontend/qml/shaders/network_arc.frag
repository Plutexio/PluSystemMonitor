#version 440
// a thin line with packets running along it, each with a fading tail:
// downloads from its start to its end on one side, uploads back on the other.

layout(location = 0) in vec2 place;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    vec2 start;
    vec2 bend;
    vec2 end;
    float halfWidth;
    float cells;
    float speed;
    float time;
    float download;
    float upload;
    vec4 downloadColor;
    vec4 uploadColor;
    vec4 lineColor;
};

// how much of a packet is here. `at` counts cells in the way it flies.
float packet(float at, float side, float busy)
{
    float inCell = fract(at - time * speed);
    // busier ones have longer tails and are thicker.
    float tail = smoothstep(1.0 - mix(0.25, 0.75, busy), 0.96, inCell) * smoothstep(1.0, 0.97, inCell);
    float thickness = mix(0.9, 2.0, busy) * mix(0.55, 1.0, tail);
    float core = 1.0 - smoothstep(thickness - 0.6, thickness + 0.6, abs(side));
    float glow = 0.35 * exp(-side * side / (6.0 * thickness));
    return tail * tail * max(core, glow) * smoothstep(0.0, 0.03, busy);
}

void main()
{
    float line = 1.0 - smoothstep(0.3, 1.3, abs(place.y));
    vec4 color = lineColor * line;
    float lane = 1.6;
    float down = packet(place.x * cells, place.y - lane, download);
    float up = packet((1.0 - place.x) * cells, place.y + lane, upload);
    // colours arrive premultiplied.
    color = mix(color, downloadColor, down);
    color = mix(color, uploadColor, up);
    fragColor = color * qt_Opacity;
}
