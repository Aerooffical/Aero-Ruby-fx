use crate::*;

#[test]
fn edge_modes_fold_indices_back_into_range() {
    assert_eq!(EdgeMode::Clamp.resolve(-3, 5), 0);
    assert_eq!(EdgeMode::Clamp.resolve(9, 5), 4);
    assert_eq!(EdgeMode::Wrap.resolve(-1, 5), 4);
    assert_eq!(EdgeMode::Wrap.resolve(7, 5), 2);
    assert_eq!(EdgeMode::Reflect.resolve(-1, 5), 0);
    assert_eq!(EdgeMode::Reflect.resolve(5, 5), 4);
    assert_eq!(EdgeMode::Reflect.resolve(6, 5), 3);
    assert_eq!(EdgeMode::from_index(1), EdgeMode::Reflect);
    assert_eq!(EdgeMode::from_index(2), EdgeMode::Wrap);
    assert_eq!(EdgeMode::from_index(99), EdgeMode::Clamp);
}

#[test]
fn bilinear_sampling_interpolates_and_honours_the_edge_mode() {
    let pixels = vec![[0.0, 0.0, 0.0, 1.0], [1.0, 0.5, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
    assert_eq!(sample_bilinear_rgba(&pixels, 2, 2, 1.0, 0.0, EdgeMode::Clamp), pixels[1]);
    let middle = sample_bilinear_rgba(&pixels, 2, 2, 0.5, 0.0, EdgeMode::Clamp);
    assert!((middle[0] - 0.5).abs() < 1e-6 && (middle[1] - 0.25).abs() < 1e-6);
    // Past the right edge: Clamp repeats the edge pixel, Wrap comes back to the first column.
    assert_eq!(sample_bilinear_rgba(&pixels, 2, 2, 3.0, 0.0, EdgeMode::Clamp), pixels[1]);
    assert_eq!(sample_bilinear_rgba(&pixels, 2, 2, 2.0, 0.0, EdgeMode::Wrap), pixels[0]);
    assert_eq!(sample_bilinear_rgba(&pixels, 0, 0, 0.0, 0.0, EdgeMode::Clamp), [0.0; 4]);
}

#[test]
fn premultiplication_round_trips_and_transparent_pixels_have_no_colour() {
    let straight = [0.8, 0.4, 0.2];
    let pixel = premultiply(straight, 0.5);
    let back = unpremultiply(pixel).expect("opaque enough");
    assert!(back.iter().zip(straight).all(|(a, b)| (a - b).abs() < 1e-6));
    assert_eq!(unpremultiply([0.0, 0.0, 0.0, 0.0]), None);
}

#[test]
fn hsv_conversion_round_trips() {
    for rgb in [[1.0, 0.0, 0.0], [0.2, 0.7, 0.4], [0.9, 0.9, 0.1], [0.3, 0.3, 0.3], [0.1, 0.2, 1.5]] {
        let back = hsv_to_rgb(rgb_to_hsv(rgb));
        assert!(back.iter().zip(rgb).all(|(a, b)| (a - b).abs() < 1e-5), "{rgb:?} came back as {back:?}");
    }
    assert!((rgb_to_hsv([0.0, 1.0, 0.0])[0] - 1.0 / 3.0).abs() < 1e-6);
}

#[test]
fn hashes_are_deterministic_and_spread_over_the_unit_range() {
    assert_eq!(hash_coords(7, 3, 10, 20), hash_coords(7, 3, 10, 20));
    assert_ne!(hash_coords(7, 3, 10, 20), hash_coords(8, 3, 10, 20));
    assert_ne!(hash_coords(7, 3, 10, 20), hash_coords(7, 3, 20, 10));
    let values: Vec<f32> = (0..2000).map(hash_f32).collect();
    assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    assert!((mean - 0.5).abs() < 0.05);
    assert_eq!(frame_key(1.0 / 24.0), frame_key(1.0 / 24.0));
    assert_ne!(frame_key(1.0 / 24.0), frame_key(2.0 / 24.0));
}

#[test]
fn screen_never_darkens_and_extends_alpha() {
    let out = screen_light([0.2, 0.5, 1.4, 0.5], [0.5, 0.5, 0.5]);
    assert!(out[0] > 0.2 && out[1] > 0.5 && out[2] >= 1.4);
    assert!(out[3] > 0.5);
    assert_eq!(blend_add([0.1, 0.2, 0.3], [0.1, 0.1, 0.1]), [0.2, 0.3, 0.4]);
}

#[test]
fn box_blur_keeps_flat_planes_flat_and_spreads_an_impulse() {
    let mut flat = vec![0.7; 12 * 9];
    box_blur_plane(&mut flat, 12, 9, 3, 2, 2, EdgeMode::Reflect);
    assert!(flat.iter().all(|v| (v - 0.7).abs() < 1e-5));

    let mut impulse = vec![0.0; 21];
    impulse[10] = 1.0;
    box_blur_plane(&mut impulse, 21, 1, 2, 0, 1, EdgeMode::Clamp);
    for (i, v) in impulse.iter().enumerate() {
        let expected = if (8..=12).contains(&i) { 0.2 } else { 0.0 };
        assert!((v - expected).abs() < 1e-6, "index {i}");
    }
}

#[test]
fn sine_table_tracks_sine() {
    let table = SinTable::new();
    for i in 0..200 {
        let turns = i as f32 * 0.037 - 3.0;
        let exact = (turns * std::f32::consts::TAU).sin();
        assert!((table.sin_turns(turns) - exact).abs() < 2e-3, "turns {turns}");
    }
    assert!((table.cos_turns(0.0) - 1.0).abs() < 1e-3);
}

#[test]
fn noise_is_deterministic_bounded_and_varies_with_time() {
    assert_eq!(fbm2(1.3, 2.7, 5, 3).to_bits(), fbm2(1.3, 2.7, 5, 3).to_bits());
    assert!((0..500).all(|i| fbm2(i as f32 * 0.31, i as f32 * 0.17, 9, 3).abs() <= 1.0));
    assert_ne!(fbm2_animated(0.4, 0.9, 0.0, 1, 2).to_bits(), fbm2_animated(0.4, 0.9, 0.5, 1, 2).to_bits());
}

#[test]
fn displacement_grid_reproduces_a_linear_field() {
    let grid = DisplacementGrid::build(30, 20, 4, |x, y| [x, 2.0 * y]);
    for (x, y) in [(0.0, 0.0), (7.5, 3.25), (29.0, 19.0), (13.0, 11.0)] {
        let [gx, gy] = grid.at(x, y);
        assert!((gx - x).abs() < 1e-4 && (gy - 2.0 * y).abs() < 1e-4, "({x}, {y})");
    }
}

#[test]
fn params_read_in_order_and_default_to_zero_when_short() {
    let values = [3.0, 1.0, 2.0, 10.0, 20.0];
    let mut params = Params::new(&values);
    assert_eq!(params.slider(), 3.0);
    assert!(params.checkbox());
    assert_eq!(params.popup(), 2);
    assert_eq!(params.point(), [10.0, 20.0]);
    assert_eq!(params.slider(), 0.0);
}
