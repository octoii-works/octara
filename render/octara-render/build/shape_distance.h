#ifndef OCTARA_SHAPE_DISTANCE
#define OCTARA_SHAPE_DISTANCE

#ifdef __METAL_VERSION__
#define SHAPE_INLINE static
#define SHAPE_VEC2 float2
#else
#define SHAPE_INLINE
#define SHAPE_VEC2 vec2
#endif

SHAPE_INLINE float rounded_corner_distance(SHAPE_VEC2 q, float radius, float half_short_side) {
    const float major = max(q.x, q.y);
    const float minor = min(q.x, q.y);
    if (minor <= 0.0f) {
        return major - radius;
    }
    const float circular_radius = half_short_side - 1e-3f;
    if (radius == 0.0f || radius >= circular_radius) {
        return length(q) - radius;
    }

    // Scale by the larger component before taking powers to keep them in range.
    const float ratio = minor / major;
    const float quartic_radius = 0.65f * half_short_side;
    float slope;
    float norm_factor;
    if (radius <= quartic_radius) {
        slope = ratio * ratio * ratio;
        norm_factor = sqrt(sqrt(1.0f + ratio * slope));
    } else {
        const float exponent = mix(4.0f, 2.0f, smoothstep(quartic_radius, circular_radius, radius));
        slope = pow(ratio, exponent - 1.0f);
        norm_factor = pow(1.0f + ratio * slope, 1.0f / exponent);
    }

    // Divide the p-norm residual by its analytical gradient magnitude. Fade
    // the correction deep inside so the distance at q = 0 has one limit.
    const float norm = major * norm_factor;
    const float inverse_gradient = (1.0f + ratio * slope) / (norm_factor * sqrt(1.0f + slope * slope));
    return (norm - radius) * mix(1.0f, inverse_gradient, smoothstep(0.0f, 0.5f * radius, norm));
}

#undef SHAPE_INLINE
#undef SHAPE_VEC2
#endif
