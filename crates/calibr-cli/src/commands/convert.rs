//! `calibr convert`, including the volume check of every mesh it tessellates from a solid.

use calibr::features::ExportMismatch;

use super::*;

/// How a refused STEP write names what `convert` made.
pub(super) const CONVERTED: &str = "convert produced geometry";

/// Options of [`run_convert`].
#[derive(Debug, Clone, Copy)]
pub struct ConvertOptions {
    /// Configuration ID overriding `active_config` for `.calibr` inputs.
    pub config: Option<u64>,
    /// Tessellation level of detail.
    pub lod: CliLod,
    /// QEM decimation retention ratio for mesh-to-CAD inputs.
    pub decimate_ratio: Option<f64>,
    /// Uniform scale factor for mesh inputs.
    pub scale: Option<f64>,
    /// Writes a mesh even when a body's kernel and mesh volume disagree.
    pub allow_volume_mismatch: bool,
    /// Emits JSON.
    pub json: bool,
}

fn solid_mismatch(
    name: &str,
    model: &BrepModel,
    solid: SolidId,
    mesh: &IoMesh,
) -> Option<ExportMismatch> {
    let kernel = model
        .mass_properties(solid, 1.0)
        .map_or(f64::NAN, |mass| mass.volume);
    ExportMismatch::check(name, kernel, &mesh.positions, &mesh.triangles)
}

fn gate(rows: &[ExportMismatch], allow: bool) -> Result<(), CliError> {
    if allow || rows.is_empty() {
        return Ok(());
    }
    Err(CliError::CheckFailed(format!(
        "export stopped, nothing was written: {}; pass --allow-volume-mismatch to write it anyway",
        ExportMismatch::summary(rows)
    )))
}

/// Bodies `doc` evaluates to; when it does not evaluate, says so on stderr and returns the `declared` STEP count.
fn evaluated_body_count(doc: &CstDocument, declared: usize) -> usize {
    match evaluate_document(doc, None, &BTreeMap::new(), &EvaluatorConfig::default()) {
        Ok(eval) => eval.bodies.len(),
        Err(err) => {
            eprintln!("warning: the document does not evaluate: {err}");
            declared
        }
    }
}

/// Converts between `.calibr`, STEP (`.step`/`.stp`), IGES (`.igs`/`.iges`), `.FCStd`, `.3dm`,
/// `.f3d`/`.f3z`, and mesh formats (`.stl`/`.obj`/`.glb`/`.3mf`), including scan-to-CAD
/// reconstruction.
#[cfg(test)]
pub fn cmd_convert(
    input: &Path,
    output: &Path,
    config: Option<u64>,
    lod: CliLod,
    decimate_ratio: Option<f64>,
    scale: Option<f64>,
    json: bool,
) -> Result<String, CliError> {
    let options = ConvertOptions {
        config,
        lod,
        decimate_ratio,
        scale,
        allow_volume_mismatch: false,
        json,
    };
    run_convert(input, output, &options)
}

/// `cmd_convert` with every option, including the one that writes a mismatched mesh.
pub fn run_convert(
    input: &Path,
    output: &Path,
    options: &ConvertOptions,
) -> Result<String, CliError> {
    let ConvertOptions {
        config,
        lod,
        decimate_ratio,
        scale,
        allow_volume_mismatch,
        json,
    } = *options;
    let mut warnings = Vec::new();
    let mut rows = Vec::new();
    let in_fmt = ConvertFormat::from_path(input)?;
    let out_fmt = ConvertFormat::from_path(output)?;

    if let Some(ratio) = decimate_ratio
        && (!ratio.is_finite() || ratio <= 0.0 || ratio > 1.0)
    {
        return Err(CliError::InvalidArgs(format!(
            "decimate-ratio must be finite and in (0.0, 1.0], got {ratio}"
        )));
    }
    if let Some(s) = scale
        && (!s.is_finite() || s <= 0.0)
    {
        return Err(CliError::InvalidArgs(format!(
            "scale must be finite and positive, got {s}"
        )));
    }

    let allowed = match in_fmt {
        ConvertFormat::Calibr | ConvertFormat::Iges => out_fmt.is_cad() || out_fmt.is_mesh(),
        ConvertFormat::Step => {
            out_fmt.is_cad() || out_fmt.is_mesh() || out_fmt == ConvertFormat::Calibr
        }
        ConvertFormat::Fcstd | ConvertFormat::ThreeDm | ConvertFormat::F3d => {
            out_fmt == ConvertFormat::Calibr || out_fmt.is_cad() || out_fmt.is_mesh()
        }
        ConvertFormat::Stl | ConvertFormat::Obj | ConvertFormat::Glb | ConvertFormat::ThreeMf => {
            out_fmt.is_mesh() || out_fmt.is_cad()
        }
    };
    if !allowed {
        return Err(CliError::InvalidArgs(format!(
            "conversion from {} to {} is not supported",
            in_fmt.as_str(),
            out_fmt.as_str()
        )));
    }

    let (bodies, triangles, bytes_written) = match in_fmt {
        ConvertFormat::Calibr => {
            let doc = read_and_parse(input)?;
            let eval_cfg = EvaluatorConfig::default();
            let eval = evaluate(&doc, config.map(ConfigId), &BTreeMap::new(), &eval_cfg)?;
            if eval.bodies.is_empty() {
                return Err(CliError::CheckFailed(
                    "document produced zero evaluated solid bodies".to_string(),
                ));
            }
            if out_fmt == ConvertFormat::Step {
                if config.is_some() {
                    return Err(CliError::InvalidArgs(
                        "--config cannot be used with STEP output; the STEP file keeps the document's active configuration"
                            .to_string(),
                    ));
                }
                let written = step_io::write_step_document(output, &doc)?;
                (eval.bodies.len(), 0, written)
            } else if out_fmt == ConvertFormat::Iges {
                let iges_text = export_evaluation_to_iges(&eval, &stem_or_default(output))?;
                let written = write_output_bytes(output, iges_text.as_bytes())?;
                (eval.bodies.len(), 0, written)
            } else {
                let mut meshes = Vec::with_capacity(eval.bodies.len());
                let tess_lod = lod.to_tessellation_lod();
                for body in eval.bodies.values() {
                    meshes.push(IoMesh::from_solid(
                        &body.name,
                        &body.solid.model,
                        body.solid.solid,
                        tess_lod,
                        None,
                    )?);
                }
                rows = eval
                    .bodies
                    .values()
                    .zip(&meshes)
                    .filter(|(body, _)| body.open_shell.is_none())
                    .filter_map(|(body, mesh)| {
                        ExportMismatch::check(
                            &body.name,
                            body.mass.volume,
                            &mesh.positions,
                            &mesh.triangles,
                        )
                    })
                    .collect();
                gate(&rows, allow_volume_mismatch)?;
                export_meshes(&meshes, output, out_fmt)?
            }
        }
        ConvertFormat::Step => {
            let raw = read_text(input)?;
            let step_doc = import_step(&raw, &StepImportConfig::default())?;
            report_warnings(&step_doc.report.warnings);
            if step_doc.bodies.is_empty() {
                return Err(CliError::CheckFailed(
                    "STEP input produced zero bodies".to_string(),
                ));
            }
            if out_fmt == ConvertFormat::Calibr {
                let doc = step_io::read_step_document(input)?;
                let written = write_output_bytes(output, doc.to_text().as_bytes())?;
                (
                    evaluated_body_count(&doc, step_doc.bodies.len()),
                    0,
                    written,
                )
            } else if out_fmt == ConvertFormat::Step {
                let export_cfg = StepExportConfig {
                    name: stem_or_default(output),
                    ..StepExportConfig::default()
                };
                let written = match step_io::read_step_history(input)? {
                    Some(doc) => step_io::write_step_document(output, &doc)?,
                    None => {
                        let step_text =
                            export_step(&step_doc.model, &step_doc.bodies, &export_cfg)?;
                        step_io::write_step_text_from(&raw, output, &step_text, CONVERTED)?
                    }
                };
                (step_doc.bodies.len(), 0, written)
            } else if out_fmt == ConvertFormat::Iges {
                let iges_cfg = IgesConfig {
                    product_name: stem_or_default(output),
                    ..IgesConfig::default()
                };
                let iges_text = export_iges(&step_doc.model, &iges_cfg)?;
                let written = write_output_bytes(output, iges_text.as_bytes())?;
                (step_doc.bodies.len(), 0, written)
            } else {
                let tess_lod = lod.to_tessellation_lod();
                let mut meshes = Vec::with_capacity(step_doc.bodies.len());
                for body in &step_doc.bodies {
                    let solid_id = match body.kind {
                        StepBodyKind::ClosedSolid(sid) => sid,
                        StepBodyKind::OpenSurface(_) => {
                            return Err(CliError::InvalidArgs(format!(
                                "body '{}' is an open surface and cannot be tessellated as a closed solid; run `calibr heal` first",
                                body.name
                            )));
                        }
                    };
                    let color = body.color.map(step_rgb_to_rgba);
                    let mut mesh =
                        IoMesh::from_solid(&body.name, &step_doc.model, solid_id, tess_lod, color)?;
                    rows.extend(solid_mismatch(&body.name, &step_doc.model, solid_id, &mesh));
                    if !body.placement.is_identity(1e-12) {
                        apply_placement_to_mesh(&mut mesh, &body.placement);
                    }
                    meshes.push(mesh);
                }
                gate(&rows, allow_volume_mismatch)?;
                export_meshes(&meshes, output, out_fmt)?
            }
        }
        ConvertFormat::Iges => {
            let raw = read_text(input)?;
            let iges_report = import_iges(&raw)?;
            let total_bodies = iges_report.solids.len() + iges_report.open_shells.len();
            if total_bodies == 0 {
                return Err(CliError::CheckFailed(
                    "IGES input produced zero solids or open shells".to_string(),
                ));
            }
            if out_fmt == ConvertFormat::Iges {
                let iges_cfg = IgesConfig {
                    product_name: stem_or_default(output),
                    ..IgesConfig::default()
                };
                let iges_text = export_iges(&iges_report.model, &iges_cfg)?;
                let written = write_output_bytes(output, iges_text.as_bytes())?;
                (total_bodies, 0, written)
            } else if out_fmt == ConvertFormat::Step {
                let mut step_bodies = Vec::with_capacity(total_bodies);
                for (idx, &sid) in iges_report.solids.iter().enumerate() {
                    step_bodies.push(StepBody {
                        name: format!("Solid_{}", idx + 1),
                        kind: StepBodyKind::ClosedSolid(sid),
                        color: None,
                        face_colors: BTreeMap::new(),
                        placement: StepPlacement::identity(),
                    });
                }
                for (idx, &sh_id) in iges_report.open_shells.iter().enumerate() {
                    step_bodies.push(StepBody {
                        name: format!("Shell_{}", idx + 1),
                        kind: StepBodyKind::OpenSurface(sh_id),
                        color: None,
                        face_colors: BTreeMap::new(),
                        placement: StepPlacement::identity(),
                    });
                }
                let export_cfg = StepExportConfig {
                    protocol: StepProtocol::Ap242,
                    unit: StepLengthUnit::Millimetre,
                    name: stem_or_default(output),
                    ..StepExportConfig::default()
                };
                let step_text = export_step(&iges_report.model, &step_bodies, &export_cfg)?;
                let written = step_io::write_step_text(output, &step_text, CONVERTED)?;
                (total_bodies, 0, written)
            } else {
                if iges_report.solids.is_empty() {
                    return Err(CliError::InvalidArgs(
                        "IGES input contains only open surfaces and no closed solids to tessellate"
                            .to_string(),
                    ));
                }
                let tess_lod = lod.to_tessellation_lod();
                let mut meshes = Vec::with_capacity(iges_report.solids.len());
                for (idx, &sid) in iges_report.solids.iter().enumerate() {
                    let name = format!("Solid_{}", idx + 1);
                    let mesh = IoMesh::from_solid(&name, &iges_report.model, sid, tess_lod, None)?;
                    rows.extend(solid_mismatch(&name, &iges_report.model, sid, &mesh));
                    meshes.push(mesh);
                }
                gate(&rows, allow_volume_mismatch)?;
                export_meshes(&meshes, output, out_fmt)?
            }
        }
        ConvertFormat::Fcstd => {
            let bytes = read_bytes(input)?;
            let fcstd_doc = import_fcstd_bytes(&bytes)?;
            if out_fmt == ConvertFormat::Calibr {
                fcstd_doc.check_settings()?;
                let cst = fcstd_doc.to_calibr_cst();
                let written = write_output_bytes(output, cst.as_bytes())?;
                (1, 0, written)
            } else {
                let (model, solids) = fcstd_to_brep(&fcstd_doc)?;
                if solids.is_empty() {
                    return Err(CliError::CheckFailed(
                        ".FCStd input produced zero B-Rep solids".to_string(),
                    ));
                }
                export_brep_solids(&model, &solids, output, options, out_fmt, &mut rows)?
            }
        }
        ConvertFormat::ThreeDm => {
            let bytes = read_bytes(input)?;
            let three_dm_doc = import_3dm_bytes(&bytes)?;
            warnings.push(THREE_DM_UNITS_WARNING.to_owned());
            warnings.extend(three_dm_doc.warnings.iter().cloned());
            if out_fmt == ConvertFormat::Calibr {
                let (bodies, cst) =
                    three_dm_to_calibr_cst(&three_dm_doc, &stem_or_default(output))?;
                let written = write_output_bytes(output, cst.as_bytes())?;
                (bodies, 0, written)
            } else {
                let mut meshes = three_dm_to_meshes(&three_dm_doc)?;
                if out_fmt.is_cad() {
                    convert_meshes_to_cad(&meshes, output, out_fmt, decimate_ratio, scale)?
                } else {
                    if let Some(s) = scale
                        && (s - 1.0).abs() > 1e-12
                    {
                        for mesh in &mut meshes {
                            for p in &mut mesh.positions {
                                p[0] *= s;
                                p[1] *= s;
                                p[2] *= s;
                            }
                        }
                    }
                    export_meshes(&meshes, output, out_fmt)?
                }
            }
        }
        ConvertFormat::F3d => {
            let bytes = read_bytes(input)?;
            let f3d_doc = import_f3d_bytes(&bytes)?;
            if out_fmt == ConvertFormat::Calibr {
                let cst = f3d_doc.to_calibr_cst();
                let written = write_output_bytes(output, cst.as_bytes())?;
                (1, 0, written)
            } else {
                let (model, solids) = f3d_to_brep(&f3d_doc, Some(&bytes))?;
                if solids.is_empty() {
                    return Err(CliError::CheckFailed(
                        ".f3d/.f3z input produced zero B-Rep solids".to_string(),
                    ));
                }
                export_brep_solids(&model, &solids, output, options, out_fmt, &mut rows)?
            }
        }
        ConvertFormat::Stl | ConvertFormat::Obj | ConvertFormat::Glb | ConvertFormat::ThreeMf => {
            let mut meshes = import_meshes(input, in_fmt)?;
            if meshes.is_empty() {
                return Err(CliError::CheckFailed(
                    "mesh input produced zero meshes".to_string(),
                ));
            }
            if out_fmt.is_cad() {
                convert_meshes_to_cad(&meshes, output, out_fmt, decimate_ratio, scale)?
            } else {
                if let Some(s) = scale
                    && (s - 1.0).abs() > 1e-12
                {
                    for mesh in &mut meshes {
                        for p in &mut mesh.positions {
                            p[0] *= s;
                            p[1] *= s;
                            p[2] *= s;
                        }
                    }
                }
                export_meshes(&meshes, output, out_fmt)?
            }
        }
    };

    let report = ConvertReport {
        input: input.display().to_string(),
        output: output.display().to_string(),
        format: out_fmt.as_str().to_string(),
        bodies,
        triangles,
        bytes_written,
        volume_mismatch: rows,
        warnings,
    };

    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }

    let mut text = format!(
        "converted {} -> {} (format={}, bodies={}, triangles={}, bytes_written={})\n",
        report.input,
        report.output,
        report.format,
        report.bodies,
        report.triangles,
        report.bytes_written
    );
    if !report.volume_mismatch.is_empty() {
        text.push_str(&format!(
            "warning: {}\n",
            ExportMismatch::summary(&report.volume_mismatch)
        ));
    }
    for warning in &report.warnings {
        text.push_str(&format!("warning: {warning}\n"));
    }
    Ok(text)
}

fn export_brep_solids(
    model: &BrepModel,
    solids: &[SolidId],
    output: &Path,
    options: &ConvertOptions,
    out_fmt: ConvertFormat,
    rows: &mut Vec<ExportMismatch>,
) -> Result<(usize, usize, usize), CliError> {
    if out_fmt == ConvertFormat::Step {
        let mut step_bodies = Vec::with_capacity(solids.len());
        for (idx, &sid) in solids.iter().enumerate() {
            step_bodies.push(StepBody {
                name: format!("Solid_{}", idx + 1),
                kind: StepBodyKind::ClosedSolid(sid),
                color: None,
                face_colors: BTreeMap::new(),
                placement: StepPlacement::identity(),
            });
        }
        let export_cfg = StepExportConfig {
            protocol: StepProtocol::Ap242,
            unit: StepLengthUnit::Millimetre,
            name: stem_or_default(output),
            ..StepExportConfig::default()
        };
        let step_text = export_step(model, &step_bodies, &export_cfg)?;
        let written = step_io::write_step_text(output, &step_text, CONVERTED)?;
        Ok((solids.len(), 0, written))
    } else if out_fmt == ConvertFormat::Iges {
        let iges_cfg = IgesConfig {
            product_name: stem_or_default(output),
            ..IgesConfig::default()
        };
        let iges_text = export_iges(model, &iges_cfg)?;
        let written = write_output_bytes(output, iges_text.as_bytes())?;
        Ok((solids.len(), 0, written))
    } else {
        let tess_lod = options.lod.to_tessellation_lod();
        let mut meshes = Vec::with_capacity(solids.len());
        for (idx, &sid) in solids.iter().enumerate() {
            let name = format!("Solid_{}", idx + 1);
            let mesh = IoMesh::from_solid(&name, model, sid, tess_lod, None)?;
            rows.extend(solid_mismatch(&name, model, sid, &mesh));
            meshes.push(mesh);
        }
        gate(rows, options.allow_volume_mismatch)?;
        export_meshes(&meshes, output, out_fmt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAD_DOC: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Bad\"\n\
feature 1 cylinder \"F1\" body=1 {\n    radius = 5 mm\n    height = 10 mm\n}\n\
feature 2 shell \"F2\" body=1 deps=1 {\n    thickness = 1 mm\n}\n";

    fn options(allow_volume_mismatch: bool) -> ConvertOptions {
        ConvertOptions {
            config: None,
            lod: CliLod::Fine,
            decimate_ratio: None,
            scale: None,
            allow_volume_mismatch,
            json: false,
        }
    }

    const SMALL_DOC: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Small\"\n\
feature 1 cylinder \"F1\" body=1 {\n    radius = 0.3 mm\n    height = 1 mm\n}\n";

    fn stops_then_writes(
        input: &Path,
        output: &Path,
        lod: CliLod,
    ) -> Result<(), Box<dyn std::error::Error>> {
        std::fs::write(output, "old")?;
        let stopped = run_convert(
            input,
            output,
            &ConvertOptions {
                lod,
                ..options(false)
            },
        );
        let Err(err) = stopped else {
            return Err(format!("{} must stop", input.display()).into());
        };
        assert!(err.to_string().contains("volumes differ by "), "{err}");
        assert_eq!(std::fs::read(output)?, b"old");
        let text = run_convert(
            input,
            output,
            &ConvertOptions {
                lod,
                ..options(true)
            },
        )?;
        assert!(text.contains("volumes differ by "), "{text}");
        assert!(std::fs::read(output)?.len() > 84);
        Ok(())
    }

    #[test]
    fn convert_of_a_mismatched_body_writes_only_when_allowed()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("calibr_convert_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let bad = dir.join("bad.calibr");
        std::fs::write(&bad, BAD_DOC)?;
        let small = dir.join("small.calibr");
        std::fs::write(&small, SMALL_DOC)?;
        let step = dir.join("small.step");
        cmd_convert(&small, &step, None, CliLod::Fine, None, None, false)?;
        let output = dir.join("out.stl");
        stops_then_writes(&bad, &output, CliLod::Fine)?;
        stops_then_writes(&step, &output, CliLod::Drag)?;
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn convert_without_geometry_keeps_the_target() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("calibr_convert_empty_{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let blank = dir.join("blank.calibr");
        std::fs::write(&blank, "calibr 1\nunits mm\nlifecycle in_work\n")?;
        let stl = dir.join("zero.stl");
        std::fs::write(&stl, [0_u8; 84])?;
        let obj = dir.join("points.obj");
        std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\n")?;
        let mut wrong = Vec::new();
        for input in [&blank, &stl, &obj] {
            for ext in ["stl", "obj", "glb", "3mf", "step", "igs"] {
                let output = dir.join(format!("out.{ext}"));
                std::fs::write(&output, "old")?;
                let result = run_convert(input, &output, &options(true));
                if result.is_ok() || std::fs::read(&output)? != b"old" {
                    wrong.push(format!("{} to {ext}: {result:?}", input.display()));
                }
            }
        }
        let backup = dir.join("out.step.bak").exists();
        std::fs::remove_dir_all(&dir)?;
        assert!(wrong.is_empty() && !backup, "{wrong:#?} backup={backup}");
        Ok(())
    }
}
