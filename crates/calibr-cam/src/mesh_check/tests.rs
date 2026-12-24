use cadr::brep::BrepError;

use super::check_mesh_volume;

const CORNERS: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [6.0, 0.0, 0.0],
    [0.0, 10.0, 0.0],
    [0.0, 0.0, 10.0],
];
const VOLUME: f64 = 100.0;
const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

fn refusal(kernel: Result<f64, BrepError>, corners: &[[f64; 3]], faces: &[[usize; 3]]) -> String {
    check_mesh_volume(kernel, corners, faces)
        .err()
        .map_or_else(String::new, |err| err.to_string())
}

#[test]
fn one_percent_of_the_kernel_volume_is_the_limit_in_both_directions() {
    for percent in [0.0, 0.99, -0.99] {
        let kernel = VOLUME / (1.0 + percent / 100.0);
        assert_eq!(refusal(Ok(kernel), &CORNERS, &FACES), "", "{percent}");
    }
    for percent in [1.01, -1.01] {
        let kernel = VOLUME / (1.0 + percent / 100.0);
        let message = refusal(Ok(kernel), &CORNERS, &FACES);
        assert!(message.contains("differ by 1.01 %"), "{message}");
    }
}

#[test]
fn an_open_mesh_is_named_open() {
    let message = refusal(Ok(VOLUME), &CORNERS, &FACES[1..]);
    assert!(
        message.contains("open") && !message.contains('%'),
        "{message}"
    );
    assert!(refusal(Ok(VOLUME), &CORNERS, &[]).contains("open"));
}

#[test]
fn volumes_that_cannot_be_compared_are_refused() {
    let inside_out = FACES.map(|[a, b, c]| [a, c, b]);
    let flat = [[0.0; 3]; 4];
    let mut nan = CORNERS;
    nan[1][0] = f64::NAN;
    for message in [
        refusal(Ok(VOLUME), &CORNERS, &inside_out),
        refusal(Ok(VOLUME), &flat, &FACES),
        refusal(Ok(VOLUME), &nan, &FACES),
        refusal(Ok(0.0), &CORNERS, &FACES),
        refusal(Ok(-VOLUME), &CORNERS, &FACES),
        refusal(Ok(f64::NAN), &CORNERS, &FACES),
    ] {
        assert!(message.contains("cannot be compared"), "{message}");
    }
    let failed = Err(BrepError::DegenerateTopology("x".to_owned()));
    assert!(refusal(failed, &CORNERS, &FACES).contains("cannot be computed"));
}
