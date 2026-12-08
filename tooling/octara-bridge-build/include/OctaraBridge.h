#ifndef OCTARA_BRIDGE_H
#define OCTARA_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

typedef struct { float x, y; } OctaraFfiPoint;
typedef struct { float width, height; } OctaraFfiSize;
typedef struct { float x, y, width, height; } OctaraFfiRect;
typedef struct { float top, right, bottom, left; } OctaraFfiInsets;

/* Straight alpha. Each bridge declares whether RGB uses sRGB or linear sRGB. */
typedef struct { float r, g, b, a; } OctaraFfiColor;

/* Borrowed UTF-8 bytes, valid for the duration of the call. */
typedef struct { const uint8_t *ptr; size_t len; } OctaraFfiStr;

/* A borrowed non-null object pointer. Ownership stays with the caller. */
typedef struct { void *ptr; } OctaraFfiHandle;

#ifdef __cplusplus
#define OCTARA_ASSERT static_assert
#define OCTARA_ALIGNOF alignof
#else
#define OCTARA_ASSERT _Static_assert
#define OCTARA_ALIGNOF _Alignof
#endif

#define OCTARA_LAYOUT(TYPE, SIZE, ALIGN) \
    OCTARA_ASSERT(sizeof(TYPE) == (SIZE), #TYPE " size"); \
    OCTARA_ASSERT(OCTARA_ALIGNOF(TYPE) == (ALIGN), #TYPE " alignment")
#define OCTARA_OFFSET(TYPE, FIELD, OFFSET) \
    OCTARA_ASSERT(offsetof(TYPE, FIELD) == (OFFSET), #TYPE "." #FIELD " offset")

OCTARA_LAYOUT(OctaraFfiPoint, 8, 4);
OCTARA_OFFSET(OctaraFfiPoint, x, 0);
OCTARA_OFFSET(OctaraFfiPoint, y, 4);

OCTARA_LAYOUT(OctaraFfiSize, 8, 4);
OCTARA_OFFSET(OctaraFfiSize, width, 0);
OCTARA_OFFSET(OctaraFfiSize, height, 4);

OCTARA_LAYOUT(OctaraFfiRect, 16, 4);
OCTARA_OFFSET(OctaraFfiRect, x, 0);
OCTARA_OFFSET(OctaraFfiRect, y, 4);
OCTARA_OFFSET(OctaraFfiRect, width, 8);
OCTARA_OFFSET(OctaraFfiRect, height, 12);

OCTARA_LAYOUT(OctaraFfiInsets, 16, 4);
OCTARA_OFFSET(OctaraFfiInsets, top, 0);
OCTARA_OFFSET(OctaraFfiInsets, right, 4);
OCTARA_OFFSET(OctaraFfiInsets, bottom, 8);
OCTARA_OFFSET(OctaraFfiInsets, left, 12);

OCTARA_LAYOUT(OctaraFfiColor, 16, 4);
OCTARA_OFFSET(OctaraFfiColor, r, 0);
OCTARA_OFFSET(OctaraFfiColor, g, 4);
OCTARA_OFFSET(OctaraFfiColor, b, 8);
OCTARA_OFFSET(OctaraFfiColor, a, 12);

OCTARA_LAYOUT(OctaraFfiStr, 2 * sizeof(void *), OCTARA_ALIGNOF(void *));
OCTARA_OFFSET(OctaraFfiStr, ptr, 0);
OCTARA_OFFSET(OctaraFfiStr, len, sizeof(void *));

OCTARA_LAYOUT(OctaraFfiHandle, sizeof(void *), OCTARA_ALIGNOF(void *));
OCTARA_OFFSET(OctaraFfiHandle, ptr, 0);

#undef OCTARA_OFFSET
#undef OCTARA_LAYOUT
#undef OCTARA_ALIGNOF
#undef OCTARA_ASSERT

#endif
