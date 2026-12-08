use super::channels;

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
const CUBE_FLOORS: [u8; 256] = cube_floors();
const LINEAR_SRGB: [f32; 256] = linear_srgb();
const LMS_START: u32 = (1.0f32 / 65_536.0).to_bits();
const LMS_SHIFT: u32 = 17;
const LMS_STEPS: usize = ((1.0f32.to_bits() - LMS_START) >> LMS_SHIFT) as usize;
const LMS_ROOTS: [f32; LMS_STEPS + 2] = lms_roots();
const CUBE_OFFSETS: [usize; 8] = [0, 1, 6, 7, 36, 37, 42, 43];
const CUBE: [Candidates; 125] = cube();
const NEUTRALS: [(f32, u8); 30] = neutrals();
const ANSI16: [Candidates; 2] = ansi_palette();
const ACHROMATIC: f32 = 0.015;

#[derive(Clone, Copy)]
struct Candidates {
    // Keep each component contiguous so the distance calculation vectorizes.
    lightness: [f32; 8],
    a: [f32; 8],
    b: [f32; 8],
}

impl Candidates {
    const EMPTY: Self = Self { lightness: [0.0; 8], a: [0.0; 8], b: [0.0; 8] };

    const fn set(&mut self, index: usize, [l, a, b]: [f32; 3]) {
        self.lightness[index] = l;
        self.a[index] = a;
        self.b[index] = b;
    }

    #[inline]
    fn distances(&self, [l, a, b]: [f32; 3]) -> [f32; 8] {
        std::array::from_fn(|i| {
            let dl = l - self.lightness[i];
            let da = a - self.a[i];
            let db = b - self.b[i];
            // Penalize candidates in the opposite half of the hue plane.
            let hue = a * self.a[i] + b * self.b[i];
            let hue_penalty = (hue.abs() - hue) * 0.5;
            dl * dl + 2.25 * (da * da + db * db) + hue_penalty
        })
    }
}

/// Match low-chroma colors by lightness and keep tinted colors in the xterm cube.
pub(crate) fn indexed(color: u32) -> u8 {
    let rgb = channels(color);
    let lab = oklab(rgb);
    if chroma_squared(lab) < ACHROMATIC * ACHROMATIC {
        let lightness = lab[0];
        let upper = NEUTRALS.partition_point(|&(midpoint, _)| midpoint < lightness);
        return NEUTRALS[upper].1;
    }

    let [r, g, b] = rgb.map(|channel| usize::from(CUBE_FLOORS[usize::from(channel)]));
    let distances = CUBE[25 * r + 5 * g + b].distances(lab);
    let (_, index) = nearest(&distances);
    (16 + 36 * r + 6 * g + b + CUBE_OFFSETS[index]) as u8
}

pub(crate) fn ansi16(color: u32) -> u8 {
    let lab = oklab(channels(color));
    let chromatic = chroma_squared(lab) >= 0.03 * 0.03 && (0.20..=0.96).contains(&lab[0]);
    let [mut low, mut bright] = ANSI16.each_ref().map(|candidates| candidates.distances(lab));
    if chromatic {
        low[0] = f32::INFINITY;
        low[7] = f32::INFINITY;
        bright[0] = f32::INFINITY;
        bright[7] = f32::INFINITY;
    }
    let (low_distance, low_index) = nearest(&low);
    let (bright_distance, bright_index) = nearest(&bright);
    if low_distance <= bright_distance { low_index as u8 } else { 8 + bright_index as u8 }
}

fn chroma_squared([_, a, b]: [f32; 3]) -> f32 {
    a * a + b * b
}

fn nearest(distances: &[f32; 8]) -> (f32, usize) {
    let mut best = (f32::INFINITY, 0);
    for (index, &distance) in distances.iter().enumerate() {
        if distance < best.0 {
            best = (distance, index);
        }
    }
    best
}

const fn cube_floors() -> [u8; 256] {
    let mut floors = [0; 256];
    let mut channel = 0;
    let mut floor = 0;
    while channel < floors.len() {
        if floor < 4 && channel >= CUBE_LEVELS[floor + 1] as usize {
            floor += 1;
        }
        floors[channel] = floor as u8;
        channel += 1;
    }
    floors
}

fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    lab(lms(rgb).map(cube_root))
}

fn cube_root(value: f32) -> f32 {
    // Each octave has 64 intervals in the float's bit representation. The
    // smallest nonzero LMS channel from 8-bit sRGB exceeds 2^-16.
    let bits = value.to_bits().saturating_sub(LMS_START);
    let index = ((bits >> LMS_SHIFT) as usize).min(LMS_STEPS);
    let fraction = (bits & ((1 << LMS_SHIFT) - 1)) as f32 * (1.0 / (1 << LMS_SHIFT) as f32);
    let root = LMS_ROOTS[index] + fraction * (LMS_ROOTS[index + 1] - LMS_ROOTS[index]);
    if value == 0.0 { 0.0 } else { root }
}

const fn exact_cube_root(value: f32) -> f32 {
    let mut root = 1.0;
    let mut step = 0;
    while step < 18 {
        root = (2.0 * root + value / (root * root)) * (1.0 / 3.0);
        step += 1;
    }
    root
}

const fn lms_roots() -> [f32; LMS_STEPS + 2] {
    let mut roots = [0.0; LMS_STEPS + 2];
    let mut i = 0;
    while i < roots.len() {
        roots[i] = exact_cube_root(f32::from_bits(LMS_START + ((i as u32) << LMS_SHIFT)));
        i += 1;
    }
    roots
}

const fn lms([r, g, b]: [u8; 3]) -> [f32; 3] {
    let (r, g, b) = (LINEAR_SRGB[r as usize], LINEAR_SRGB[g as usize], LINEAR_SRGB[b as usize]);
    [
        0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b,
        0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b,
        0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b,
    ]
}

const fn lab([l, m, s]: [f32; 3]) -> [f32; 3] {
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

const fn linear_srgb() -> [f32; 256] {
    let mut channels = [0.0; 256];
    let mut i = 0;
    while i < channels.len() {
        let value = i as f32 / 255.0;
        channels[i] = if i <= 10 {
            value / 12.92
        } else {
            let x = (value + 0.055) / 1.055;
            // x^2.4 = x^2 × (fifth root of x)^2.
            let mut root = 1.0;
            let mut step = 0;
            while step < 12 {
                root = (4.0 * root + x / (root * root * root * root)) / 5.0;
                step += 1;
            }
            x * x * root * root
        };
        i += 1;
    }
    channels
}

const fn palette_lab(rgb: [u8; 3]) -> [f32; 3] {
    const fn root(value: f32) -> f32 {
        if value == 0.0 { 0.0 } else { exact_cube_root(value) }
    }
    let [l, m, s] = lms(rgb);
    lab([root(l), root(m), root(s)])
}

const fn cube() -> [Candidates; 125] {
    let mut colors = [[0.0; 3]; 216];
    let mut i = 0;
    while i < colors.len() {
        colors[i] = if i % 43 == 0 {
            // Neutral entries can never win the chromatic search.
            [f32::INFINITY, 0.0, 0.0]
        } else {
            palette_lab([CUBE_LEVELS[i / 36], CUBE_LEVELS[i / 6 % 6], CUBE_LEVELS[i % 6]])
        };
        i += 1;
    }
    let mut cube = [Candidates::EMPTY; 125];
    i = 0;
    while i < cube.len() {
        let index = 36 * (i / 25) + 6 * (i / 5 % 5) + i % 5;
        let mut vertex = 0;
        while vertex < CUBE_OFFSETS.len() {
            cube[i].set(vertex, colors[index + CUBE_OFFSETS[vertex]]);
            vertex += 1;
        }
        i += 1;
    }
    cube
}

const fn neutrals() -> [(f32, u8); 30] {
    // Merge the ramp with the six neutral cube entries, then store the
    // lightness boundary between each entry and its successor.
    let mut entries = [(0.0, 0); 30];
    let (mut cube, mut gray, mut i) = (0, 0, 0);
    while i < entries.len() {
        let ramp_level = 8 + 10 * gray;
        let (level, index) = if gray == 24 || CUBE_LEVELS[cube] < ramp_level {
            let entry = (CUBE_LEVELS[cube], 16 + 43 * cube as u8);
            cube += 1;
            entry
        } else {
            let entry = (ramp_level, 232 + gray);
            gray += 1;
            entry
        };
        entries[i] = (palette_lab([level; 3])[0], index);
        i += 1;
    }
    i = 0;
    while i < entries.len() - 1 {
        entries[i].0 = (entries[i].0 + entries[i + 1].0) * 0.5;
        i += 1;
    }
    entries[i].0 = f32::INFINITY;
    entries
}

const fn ansi_palette() -> [Candidates; 2] {
    let mut table = [Candidates::EMPTY; 2];
    let mut i = 0;
    while i < 16 {
        let level = if i < 8 { 128 } else { 255 };
        let rgb = match i {
            7 => [192; 3],
            8 => [128; 3],
            _ => [level * (i as u8 & 1), level * (i as u8 >> 1 & 1), level * (i as u8 >> 2 & 1)],
        };
        table[i / 8].set(i % 8, palette_lab(rgb));
        i += 1;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xterm_rgb(index: u8) -> [u8; 3] {
        if index >= 232 {
            return [8 + 10 * (index - 232); 3];
        }
        let cube = usize::from(index - 16);
        [CUBE_LEVELS[cube / 36], CUBE_LEVELS[cube / 6 % 6], CUBE_LEVELS[cube % 6]]
    }

    #[test]
    fn neutral_ramp_remains_neutral_and_uses_black_white_and_cube_gray() {
        let gray = |level: u8| indexed(u32::from(level) * 0x010101);
        assert_eq!([gray(0), gray(8), gray(95), gray(238), gray(255)], [16, 232, 59, 255, 231]);
        let mut previous = 0;
        for level in 0..=255 {
            let [r, g, b] = xterm_rgb(gray(level));
            assert_eq!([r, g, b], [r; 3]);
            assert!(r >= previous);
            previous = r;
        }
        for color in [0x151619, 0x1d1e22, 0x27292e, 0xf3f3f4, 0xfafafa, 0xe7e8ea, 0xb5b9bf, 0x4e5056] {
            let [r, g, b] = xterm_rgb(indexed(color));
            assert_eq!([r, g, b], [r; 3], "#{color:06x}");
        }
    }

    #[test]
    fn tinted_colors_do_not_collapse_into_neutral_entries() {
        for color in [
            0x263a32, 0x402e36, 0x283955, 0x354461, 0x48432c, 0x91b5ee, 0x91c7a9, 0xd7b47a, 0xe2a1a7, 0xe3efe7, 0xf6e4e6, 0xe1eaf6,
            0xd8e4f2, 0xe6e2c5, 0x315d97, 0x35664f, 0x815b24, 0xa53d48,
        ] {
            let [r, g, b] = xterm_rgb(indexed(color));
            assert!([r, g, b] != [r; 3], "#{color:06x}");
        }
        for (added, removed) in [(0x263a32, 0x402e36), (0xe3efe7, 0xf6e4e6)] {
            let green = oklab(xterm_rgb(indexed(added)));
            let red = oklab(xterm_rgb(indexed(removed)));
            assert!(green[1] < 0.0 && red[1] > 0.0);
        }
    }

    #[test]
    fn ansi16_preserves_chromatic_roles_and_neutral_endpoints() {
        for color in [0x263a32, 0x402e36, 0x283955, 0x354461, 0x48432c, 0x315d97, 0x35664f, 0x815b24, 0xa53d48] {
            assert!(matches!(ansi16(color), 1..=6 | 9..=14), "#{color:06x}");
        }
        for (color, expected) in [(0x000000, 0), (0x010008, 0), (0x808080, 8), (0xc0c0c0, 7), (0xfffcfa, 15), (0xffffff, 15)] {
            assert_eq!(ansi16(color), expected, "#{color:06x}");
        }
    }

    #[test]
    fn lookup_conversion_matches_oklab_reference() {
        for r in [0, 1, 8, 10, 11, 95, 135, 175, 215, 255] {
            for g in [0, 1, 32, 127, 255] {
                for b in [0, 1, 64, 213, 255] {
                    let rgb = [r, g, b];
                    let linear = rgb.map(|channel| {
                        let x = f32::from(channel) / 255.0;
                        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
                    });
                    for (byte, exact) in rgb.into_iter().zip(linear) {
                        assert!((LINEAR_SRGB[usize::from(byte)] - exact).abs() < 1e-6);
                    }
                    let reference = lab(lms(rgb).map(f32::cbrt));
                    for (value, exact) in oklab(rgb).into_iter().zip(reference) {
                        assert!((value - exact).abs() < 1e-5, "{rgb:?}: {value} vs {exact}");
                    }
                }
            }
        }
    }
}
