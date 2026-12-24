//! `export_inp` must write the solver's nodal load vector as `*CLOAD` in the static step.

use calibr_sim::{
    DirichletBc, ElementOrder, IsotropicMaterial, NodalLoad, SimError, export_inp,
    generate_tet_mesh_from_box,
};

fn cload_rows(inp: &str) -> Vec<(usize, usize, f64)> {
    let mut rows = Vec::new();
    let mut in_cload = false;
    for line in inp.lines() {
        if line.starts_with('*') {
            in_cload = line.starts_with("*CLOAD");
            continue;
        }
        if in_cload {
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            if let [n, d, v] = parts.as_slice() {
                rows.push((
                    n.parse().unwrap_or(0),
                    d.parse().unwrap_or(0),
                    v.parse().unwrap_or(f64::NAN),
                ));
            }
        }
    }
    rows
}

#[test]
fn export_inp_writes_solver_nodal_loads_as_cload() -> Result<(), Box<dyn std::error::Error>> {
    let mesh = generate_tet_mesh_from_box(
        [0.0, 0.0, 0.0],
        [20.0, 5.0, 5.0],
        2,
        1,
        1,
        ElementOrder::Tet10Straight,
    )?;
    let fixed = mesh.named_sets.get("x_min").ok_or("missing x_min")?.clone();
    let loaded = mesh.named_sets.get("x_max").ok_or("missing x_max")?.clone();
    let bcs = vec![DirichletBc {
        nodes: fixed,
        fix_xyz: [true, true, true],
        prescribed_mm: [0.0; 3],
    }];
    let per_node = -500.0 / (loaded.len() as f64);
    let loads: Vec<NodalLoad> = loaded
        .iter()
        .map(|&node| NodalLoad {
            node,
            force_n: [0.0, 0.0, per_node],
        })
        .collect();

    let inp = export_inp(&mesh, &IsotropicMaterial::steel(), &bcs, &loads)?;
    let step = inp.find("*STEP").ok_or("missing *STEP")?;
    let cload = inp.find("*CLOAD").ok_or("missing *CLOAD")?;
    assert!(cload > step, "*CLOAD must sit inside the static step");
    assert!(inp.contains("*END STEP"));

    let rows = cload_rows(&inp);
    assert_eq!(rows.len(), loaded.len());
    let total_z: f64 = rows
        .iter()
        .filter(|(_, d, _)| *d == 3)
        .map(|(_, _, v)| v)
        .sum();
    assert!((total_z + 500.0).abs() < 1e-9, "total Fz = {total_z}");
    for &node in &loaded {
        let row = rows
            .iter()
            .find(|(n, _, _)| *n == node + 1)
            .ok_or("loaded node missing from *CLOAD")?;
        assert_eq!(row.1, 3);
        assert!((row.2 - per_node).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn export_inp_sums_duplicate_loads_per_dof() -> Result<(), Box<dyn std::error::Error>> {
    let mesh = generate_tet_mesh_from_box(
        [0.0, 0.0, 0.0],
        [20.0, 5.0, 5.0],
        2,
        1,
        1,
        ElementOrder::Tet10Straight,
    )?;
    let node = *mesh
        .named_sets
        .get("x_max")
        .ok_or("missing x_max")?
        .iter()
        .next()
        .ok_or("empty")?;
    let loads = vec![
        NodalLoad {
            node,
            force_n: [1.0, 0.0, 2.0],
        },
        NodalLoad {
            node,
            force_n: [0.5, 0.0, -0.5],
        },
    ];
    let inp = export_inp(&mesh, &IsotropicMaterial::steel(), &[], &loads)?;
    let rows: Vec<_> = cload_rows(&inp)
        .into_iter()
        .filter(|(n, _, _)| *n == node + 1)
        .collect();
    assert_eq!(rows.len(), 2);
    let fx = rows.iter().find(|r| r.1 == 1).ok_or("missing Fx row")?.2;
    let fz = rows.iter().find(|r| r.1 == 3).ok_or("missing Fz row")?.2;
    assert!((fx - 1.5).abs() < 1e-12);
    assert!((fz - 1.5).abs() < 1e-12);
    Ok(())
}

#[test]
fn export_inp_rejects_loads_it_cannot_write() -> Result<(), Box<dyn std::error::Error>> {
    let mesh = generate_tet_mesh_from_box(
        [0.0, 0.0, 0.0],
        [20.0, 5.0, 5.0],
        2,
        1,
        1,
        ElementOrder::Tet10Straight,
    )?;
    let out_of_range = vec![NodalLoad {
        node: mesh.nodes.len(),
        force_n: [0.0, 0.0, 1.0],
    }];
    assert!(matches!(
        export_inp(&mesh, &IsotropicMaterial::steel(), &[], &out_of_range),
        Err(SimError::Export(_))
    ));
    let non_finite = vec![NodalLoad {
        node: 0,
        force_n: [f64::NAN, 0.0, 0.0],
    }];
    assert!(matches!(
        export_inp(&mesh, &IsotropicMaterial::steel(), &[], &non_finite),
        Err(SimError::Export(_))
    ));
    Ok(())
}

#[test]
fn export_inp_requests_node_displacement_and_element_stress()
-> Result<(), Box<dyn std::error::Error>> {
    let mesh = generate_tet_mesh_from_box(
        [0.0, 0.0, 0.0],
        [20.0, 5.0, 5.0],
        2,
        1,
        1,
        ElementOrder::Tet10Straight,
    )?;
    let fixed = mesh.named_sets.get("x_min").ok_or("missing x_min")?.clone();
    let bcs = vec![DirichletBc {
        nodes: fixed,
        fix_xyz: [true, true, true],
        prescribed_mm: [0.0; 3],
    }];
    let inp = export_inp(&mesh, &IsotropicMaterial::steel(), &bcs, &[])?;
    let step = inp.find("*STEP").ok_or("missing *STEP")?;
    let end = inp.find("*END STEP").ok_or("missing *END STEP")?;
    let node_file = inp.find("*NODE FILE\nU\n").ok_or("missing *NODE FILE U")?;
    let el_file = inp.find("*EL FILE\nS\n").ok_or("missing *EL FILE S")?;
    assert!(node_file > step && el_file > step && node_file < end && el_file < end);
    Ok(())
}

#[test]
fn export_inp_tet4_without_loads_still_requests_displacement_and_stress()
-> Result<(), Box<dyn std::error::Error>> {
    let mesh = generate_tet_mesh_from_box(
        [0.0, 0.0, 0.0],
        [20.0, 5.0, 5.0],
        2,
        1,
        1,
        ElementOrder::Tet4,
    )?;
    let fixed = mesh.named_sets.get("x_min").ok_or("missing x_min")?.clone();
    let bcs = vec![DirichletBc {
        nodes: fixed,
        fix_xyz: [true, true, true],
        prescribed_mm: [0.0; 3],
    }];
    let inp = export_inp(&mesh, &IsotropicMaterial::steel(), &bcs, &[])?;
    let step = inp.find("*STEP").ok_or("missing *STEP")?;
    let end = inp.find("*END STEP").ok_or("missing *END STEP")?;
    let node_file = inp.find("*NODE FILE\nU\n").ok_or("missing *NODE FILE U")?;
    let el_file = inp.find("*EL FILE\nS\n").ok_or("missing *EL FILE S")?;
    assert!(node_file > step && el_file > step && node_file < end && el_file < end);
    Ok(())
}
