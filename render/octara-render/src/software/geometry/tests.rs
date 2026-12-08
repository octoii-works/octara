use super::{rounded_corner_distance, rounded_distance};

#[test]
fn circles_and_capsules_keep_the_euclidean_distance() {
    for [x, y] in [[0.0, 0.0], [3.0, 9.0], [18.0, 7.0], [-24.0, -14.0]] {
        let (x, y): (f64, f64) = (x, y);
        let circle = rounded_distance([-10.0, -10.0, 10.0, 10.0], [30.0; 4], [x, y]);
        assert!((circle - (x.hypot(y) - 10.0)).abs() < 1e-12);

        for radius in [10.0, 9.9995] {
            let horizontal = rounded_distance([-20.0, -10.0, 20.0, 10.0], [radius; 4], [x, y]);
            let vertical = rounded_distance([-10.0, -20.0, 10.0, 20.0], [radius; 4], [y, x]);
            let q = [x.abs() - 20.0 + radius, y.abs() - 10.0 + radius];
            let expected = q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - radius;
            assert!((horizontal - expected).abs() < 1e-12);
            assert!((vertical - expected).abs() < 1e-12);
        }
    }
}

#[test]
fn quartic_corner_offsets_measure_half_a_point_along_the_normal() {
    let radius = 13.0;
    let limit = 20.0;
    for u in [0.0_f64, 0.4, 0.7, 2.0_f64.powf(-0.25), 1.0] {
        let v = (1.0 - u.powi(4)).powf(0.25);
        let magnitude = u.powi(3).hypot(v.powi(3));
        for expected in [-0.5, 0.0, 0.5] {
            let q = [radius * u + expected * u.powi(3) / magnitude, radius * v + expected * v.powi(3) / magnitude];
            let actual = rounded_corner_distance(q, radius, limit);
            assert!((actual - expected).abs() < 0.015, "at ({u}, {v}) measured {actual} for {expected}");
        }
    }
}

#[test]
fn the_exponent_transitions_continuously_to_a_circle() {
    let limit = 20.0;
    let quartic_diagonal = 2.0_f64.powf(-0.25);
    let distance = |radius| rounded_corner_distance([radius * quartic_diagonal; 2], radius, limit) / radius;
    let ratios = [0.65, 0.7, 0.8, 0.9, 1.0];
    assert!(distance(limit * ratios[0]).abs() < 1e-12);
    assert!(ratios.map(|ratio| distance(limit * ratio)).windows(2).all(|pair| pair[0] < pair[1]));
    for threshold in [limit * 0.65, limit - 1e-3] {
        assert!((distance(threshold + 1e-4) - distance(threshold - 1e-4)).abs() < 1e-8);
    }
}

#[test]
fn the_corner_field_has_no_seam_at_the_corner_center() {
    let radius = 13.0;
    for q in [[0.0, 0.0], [1e-8, 0.0], [1e-8, 1e-8], [1e-8, 2e-8], [1e-8, -1e-8]] {
        assert!((rounded_corner_distance(q, radius, 20.0) + radius).abs() < 3e-8);
    }
}
