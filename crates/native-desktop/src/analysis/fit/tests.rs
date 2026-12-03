use super::*;
use biquad::Shape;

#[test]
fn recovers_shelf_bell_and_independent_output_gain() {
    let hz: Vec<_> = (0..160)
        .map(|i| 20. * 1000_f64.powf(f64::from(i) / 159.))
        .collect();
    let grid = Grid::new(48_000., &hz);
    let shelf = grid.response(Band {
        shape: Shape::LowShelf,
        hz: 140.,
        q: 0.72,
        db: 5.,
    });
    let bell = grid.response(Band {
        shape: Shape::Bell,
        hz: 2300.,
        q: 2.,
        db: -7.,
    });
    let db = shelf.iter().zip(bell).map(|(s, b)| s + b - 3.).collect();
    let curve = Curve {
        hz,
        db,
        rate: 48000.,
        mid_side: false,
        input: 0,
        output: 0,
        quality: Ok(vec![]),
    };
    let fit = curve.fit(2, &AtomicBool::new(false)).unwrap();
    assert_eq!(fit.bands.len(), 2);
    assert!(
        fit.rms < 0.015 && fit.max < 0.05,
        "RMS {}, max {}",
        fit.rms,
        fit.max
    );
    assert!(
        fit.bands
            .iter()
            .any(|b| b.shape == Shape::Bell && (b.hz - 2300.).abs() < 20.)
    );
    let preset = fit.preset();
    assert_eq!(preset["format"], "heron-eq");
    assert_eq!(preset["config"]["bands"][0]["id"], 1);
    assert_eq!(preset["config"]["bands"][1]["channel"], "Stereo");
    assert_eq!(preset["config"]["output_gain_db"], fit.gain);
    assert_eq!(
        curve.fit(2, &AtomicBool::new(true)).unwrap_err(),
        "Fit cancelled"
    );
}
