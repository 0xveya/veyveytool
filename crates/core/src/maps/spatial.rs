//! Toolkit-independent map geometry, calibration and picking primitives.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
pub type Point3 = [f64; 3];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Primitive {
    Point {
        position: Point3,
        radius: f64,
    },
    Polyline {
        points: Vec<Point3>,
    },
    Polygon {
        vertices: Vec<Point3>,
    },
    Mesh {
        vertices: Vec<Point3>,
        triangles: Vec<[u32; 3]>,
    },
    Box {
        min: Point3,
        max: Point3,
    },
}

impl Primitive {
    pub fn validate(&self) -> Result<()> {
        let finite = |p: &Point3| p.iter().all(|n| n.is_finite());
        match self {
            Self::Point { position, radius } => ensure!(
                finite(position) && radius.is_finite() && *radius >= 0.,
                "Invalid point primitive"
            ),
            Self::Polyline { points } => ensure!(
                points.len() >= 2 && points.iter().all(finite),
                "Invalid polyline"
            ),
            Self::Polygon { vertices } => ensure!(
                vertices.len() >= 3 && vertices.iter().all(finite),
                "Invalid polygon"
            ),
            Self::Mesh {
                vertices,
                triangles,
            } => {
                ensure!(
                    !triangles.is_empty() && vertices.iter().all(finite),
                    "Invalid mesh vertices"
                );
                ensure!(
                    triangles
                        .iter()
                        .flatten()
                        .all(|i| (*i as usize) < vertices.len()),
                    "Mesh index out of bounds"
                );
            }
            Self::Box { min, max } => ensure!(
                finite(min) && finite(max) && (0..3).all(|i| min[i] <= max[i]),
                "Invalid bounds"
            ),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Surface {
    pub id: String,
    pub space_id: String,
    pub floor_id: Option<String>,
    pub geometry: Primitive,
    /// Explicit authoring decision; imported object origins are not landing surfaces.
    pub landing_surface: bool,
    pub evidence: super::Evidence,
}

/// Affine source-to-native calibration. No transform is inferred from names.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Affine3 {
    pub rows: [[f64; 4]; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Calibration {
    pub from: String,
    pub to: String,
    pub transform: Affine3,
    pub evidence: super::Evidence,
    /// False until checked against native coordinates for this source build.
    pub verified: bool,
}

impl Calibration {
    pub fn apply(&self, position: &super::Position) -> Result<super::Position> {
        ensure!(self.verified, "Calibration has not been verified");
        ensure!(
            position.space_id == self.from,
            "Calibration belongs to another source space"
        );
        self.transform.inverse()?;
        Ok(super::Position {
            space_id: self.to.clone(),
            coordinates: self.transform.transform(position.coordinates)?,
            accuracy: super::Accuracy::Calibrated,
        })
    }
}
impl Affine3 {
    pub fn transform(&self, p: Point3) -> Result<Point3> {
        ensure!(
            p.iter().all(|n| n.is_finite()) && self.rows.iter().flatten().all(|n| n.is_finite()),
            "Non-finite transform"
        );
        let result = self
            .rows
            .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
        ensure!(result.iter().all(|n| n.is_finite()), "Transform overflow");
        Ok(result)
    }

    pub fn inverse(&self) -> Result<Self> {
        ensure!(
            self.rows.iter().flatten().all(|n| n.is_finite()),
            "Non-finite calibration"
        );
        let scale = self
            .rows
            .iter()
            .flat_map(|r| &r[..3])
            .map(|n| n.abs())
            .fold(0., f64::max);
        ensure!(scale > 0., "Singular calibration");
        let [a, b, c] = self
            .rows
            .map(|r| [r[0] / scale, r[1] / scale, r[2] / scale]);
        let cross_bc = cross(b, c);
        let determinant = dot(a, cross_bc);
        ensure!(
            determinant.is_finite() && determinant.abs() > 1e-12,
            "Singular calibration"
        );
        let columns =
            [cross_bc, cross(c, a), cross(a, b)].map(|r| r.map(|n| n / determinant / scale));
        let translation = self.rows.map(|r| r[3]);
        let rows = std::array::from_fn(|i| {
            let r = [columns[0][i], columns[1][i], columns[2][i]];
            [r[0], r[1], r[2], -dot(r, translation)]
        });
        ensure!(
            rows.iter().flatten().all(|n| n.is_finite()),
            "Calibration inverse overflow"
        );
        Ok(Self { rows })
    }
}

/// Top-down picking requires a chosen elevation; screen coordinates supply no Y.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanView {
    pub min_xz: [f64; 2],
    pub max_xz: [f64; 2],
    pub pixels: [f64; 2],
}
impl PlanView {
    pub fn point_at(&self, pixel: [f64; 2], elevation: f64) -> Result<Point3> {
        ensure!(
            self.min_xz
                .iter()
                .chain(&self.max_xz)
                .chain(&self.pixels)
                .chain(&pixel)
                .all(|n| n.is_finite())
                && elevation.is_finite(),
            "Non-finite map click"
        );
        ensure!(
            (0..2).all(|i| self.pixels[i] > 0.
                && self.max_xz[i] > self.min_xz[i]
                && pixel[i] >= 0.
                && pixel[i] <= self.pixels[i]),
            "Click outside map viewport"
        );
        let x = self.min_xz[0] + pixel[0] / self.pixels[0] * (self.max_xz[0] - self.min_xz[0]);
        let z = self.max_xz[1] - pixel[1] / self.pixels[1] * (self.max_xz[1] - self.min_xz[1]);
        ensure!(x.is_finite() && z.is_finite(), "Map projection overflow");
        Ok([x, elevation, z])
    }
}

#[derive(Clone, Debug)]
pub struct Ray {
    pub origin: Point3,
    pub direction: Point3,
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub triangle: usize,
    pub position: Point3,
    pub distance: f64,
    pub normal: Point3,
}

#[derive(Clone, Debug)]
pub struct SurfaceHit {
    pub surface_id: String,
    pub space_id: String,
    pub landing_surface: bool,
    pub hit: Hit,
}

pub fn pick_surface(
    surfaces: &[Surface],
    space_id: &str,
    floor_id: Option<&str>,
    ray: &Ray,
) -> Result<Option<SurfaceHit>> {
    let mut nearest: Option<SurfaceHit> = None;
    for surface in surfaces.iter().filter(|s| {
        s.space_id == space_id && floor_id.is_none_or(|f| s.floor_id.as_deref() == Some(f))
    }) {
        if !matches!(surface.geometry, Primitive::Mesh { .. }) {
            continue;
        }
        if let Some(hit) = ray.intersect(&surface.geometry)? {
            if nearest
                .as_ref()
                .is_some_and(|n| n.hit.distance <= hit.distance)
            {
                continue;
            }
            nearest = Some(SurfaceHit {
                surface_id: surface.id.clone(),
                space_id: space_id.into(),
                landing_surface: surface.landing_surface,
                hit,
            });
        }
    }
    Ok(nearest)
}
fn sub(a: Point3, b: Point3) -> Point3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Point3, b: Point3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: Point3, b: Point3) -> Point3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Ray {
    /// Nearest triangle across stacked floors; no implicit snapping to object origins.
    pub fn intersect(&self, geometry: &Primitive) -> Result<Option<Hit>> {
        geometry.validate()?;
        ensure!(
            self.origin
                .iter()
                .chain(&self.direction)
                .all(|n| n.is_finite()),
            "Non-finite ray"
        );
        let magnitude = dot(self.direction, self.direction).sqrt();
        ensure!(
            magnitude.is_finite() && magnitude > f64::EPSILON,
            "Invalid ray direction"
        );
        let direction = self.direction.map(|n| n / magnitude);
        let Primitive::Mesh {
            vertices,
            triangles,
        } = geometry
        else {
            anyhow::bail!("Surface picking requires triangulated geometry")
        };
        let mut hit: Option<Hit> = None;
        for (index, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|i| vertices[i as usize]);
            let e1 = sub(b, a);
            let e2 = sub(c, a);
            let p = cross(direction, e2);
            let determinant = dot(e1, p);
            let size = dot(e1, e1).sqrt() * dot(e2, e2).sqrt();
            ensure!(size.is_finite(), "Mesh arithmetic overflow");
            if determinant.abs() <= 1e-10 * size {
                continue;
            }
            let v = sub(self.origin, a);
            let u = dot(v, p) / determinant;
            if !(0. ..=1.).contains(&u) {
                continue;
            }
            let q = cross(v, e1);
            let w = dot(direction, q) / determinant;
            if w < 0. || u + w > 1. {
                continue;
            }
            let distance = dot(e2, q) / determinant;
            if !distance.is_finite()
                || distance < 0.
                || hit.as_ref().is_some_and(|h| h.distance <= distance)
            {
                continue;
            }
            let normal = cross(e1, e2);
            let norm = dot(normal, normal).sqrt();
            ensure!(norm.is_finite() && norm > 0., "Invalid triangle normal");
            hit = Some(Hit {
                triangle: index,
                position: std::array::from_fn(|i| self.origin[i] + direction[i] * distance),
                distance,
                normal: normal.map(|n| n / norm),
            });
        }
        Ok(hit)
    }
}
