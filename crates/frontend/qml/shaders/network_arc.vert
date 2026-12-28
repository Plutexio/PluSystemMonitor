#version 440
// bends a flat strip of mesh along a quadratic curve, so only the pixels
// near the line are ever shaded.

layout(location = 0) in vec4 qt_Vertex;
layout(location = 1) in vec2 qt_MultiTexCoord0;
// along the curve 0..1, and pixels to its side
layout(location = 0) out vec2 place;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    vec2 start;
    vec2 bend;
    vec2 end;
    float halfWidth;
    // how many packets fit on it, a whole number
    float cells;
    // cells travelled per turn of `time`, a whole number, so it loops unseen
    float speed;
    float time;
    // 0..1, how busy each way is
    float download;
    float upload;
    vec4 downloadColor;
    vec4 uploadColor;
    vec4 lineColor;
};

void main()
{
    float t = qt_MultiTexCoord0.x;
    float side = qt_MultiTexCoord0.y * 2.0 - 1.0;
    vec2 along = 2.0 * (1.0 - t) * (bend - start) + 2.0 * t * (end - bend);
    vec2 across = vec2(-along.y, along.x) / max(length(along), 0.001);
    vec2 point = (1.0 - t) * (1.0 - t) * start + 2.0 * t * (1.0 - t) * bend + t * t * end;
    place = vec2(t, side * halfWidth);
    gl_Position = qt_Matrix * vec4(point + across * place.y, 0.0, 1.0);
}
