// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The fakes for the reserved interfaces, as the host's `UnstableServices`.

use crate::chart::ChartSet;
use crate::fields::FakeFields;
use dhruva_plugin_host::testkit::{HostError, LatLon, UnstableServices, chart_query, fields};
use dhruva_plugin_protocol::Permission;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Services {
    pub charts: ChartSet,
    pub fields: FakeFields,
    pub permissions: Vec<Permission>,
    /// Set while a run for an AI app goes: no field is published, replaced
    /// or removed ([`crate::Kit::assist_run`]).
    pub read_only: AtomicBool,
}

impl Services {
    pub fn new(plugin_id: &str, charts: ChartSet, permissions: &[Permission]) -> Arc<Services> {
        Arc::new(Services {
            charts,
            fields: FakeFields::new(plugin_id, permissions.contains(&Permission::FieldsRead)),
            permissions: permissions.to_vec(),
            read_only: AtomicBool::new(false),
        })
    }

    fn may_change(&self) -> Result<(), HostError> {
        if self.read_only.load(Ordering::SeqCst) {
            Err(HostError::NotAllowed)
        } else {
            Ok(())
        }
    }

    fn chart_ok(&self) -> Result<(), HostError> {
        if self.permissions.contains(&Permission::ChartQuery) {
            Ok(())
        } else {
            Err(HostError::NotAllowed)
        }
    }
}

impl UnstableServices for Services {
    fn list_fields(&self) -> Result<Vec<fields::FieldInfo>, HostError> {
        self.fields.list_fields()
    }
    fn publish(
        &self,
        meta: fields::FieldMeta,
        data: Vec<fields::Grid>,
    ) -> Result<String, HostError> {
        self.may_change()?;
        self.fields.publish(meta, data)
    }
    fn replace(
        &self,
        field_id: String,
        meta: fields::FieldMeta,
        data: Vec<fields::Grid>,
    ) -> Result<(), HostError> {
        self.may_change()?;
        self.fields.replace(&field_id, meta, data)
    }
    fn remove(&self, field_id: String) -> Result<(), HostError> {
        self.may_change()?;
        self.fields.remove(&field_id)
    }
    fn remove_dataset(&self, dataset: String) -> Result<(), HostError> {
        self.may_change()?;
        self.fields.remove_dataset(&dataset)
    }
    fn sample(
        &self,
        field_ids: Vec<String>,
        points: Vec<LatLon>,
        time_ms: i64,
    ) -> Result<Vec<Vec<f32>>, HostError> {
        self.fields.sample(&field_ids, &points, time_ms)
    }
    fn read_grid(
        &self,
        field_id: String,
        area: fields::Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<fields::GridSet, HostError> {
        self.fields.read_grid(&field_id, area, from_ms, to_ms)
    }
    fn check_segments(
        &self,
        segments: Vec<chart_query::Segment>,
        options: chart_query::CheckOptions,
    ) -> Result<Vec<chart_query::SegmentResult>, HostError> {
        self.chart_ok()?;
        self.charts.check_segments(&segments, options)
    }
    fn safety_mask(
        &self,
        area: chart_query::MaskArea,
        cell_deg: f64,
        options: chart_query::CheckOptions,
    ) -> Result<chart_query::SafetyGrid, HostError> {
        self.chart_ok()?;
        self.charts.safety_mask(area, cell_deg, options)
    }
    fn safety_depth_m(&self) -> Result<f64, HostError> {
        self.chart_ok()?;
        Ok(self.charts.safety_depth_m())
    }
}
