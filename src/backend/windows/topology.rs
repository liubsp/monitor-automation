use std::collections::{HashMap, HashSet};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRecord {
    pub source_name: String,
    pub target_device_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GdiMonitorRecord {
    pub source_name: String,
    pub monitor_handle: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysicalHandleRecord {
    pub monitor_handle: usize,
    pub physical_handle: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Association {
    pub source_name: String,
    pub target_device_path: String,
    pub monitor_handle: usize,
    pub physical_handle: Option<usize>,
}

pub fn associate_topology(
    paths: &[PathRecord],
    gdi_monitors: &[GdiMonitorRecord],
    physical_handles: &[PhysicalHandleRecord],
) -> Result<Vec<Association>, TopologyError> {
    let mut path_sources = HashSet::new();
    for path in paths {
        if !path_sources.insert(path.source_name.as_str()) {
            return Err(TopologyError::SourceHasMultipleTargets(
                path.source_name.clone(),
            ));
        }
    }

    let mut monitors_by_source = HashMap::new();
    for monitor in gdi_monitors {
        if monitors_by_source
            .insert(monitor.source_name.as_str(), monitor)
            .is_some()
        {
            return Err(TopologyError::DuplicateGdiSource(
                monitor.source_name.clone(),
            ));
        }
    }

    let mut physical_by_monitor = HashMap::<usize, Vec<usize>>::new();
    for physical in physical_handles {
        physical_by_monitor
            .entry(physical.monitor_handle)
            .or_default()
            .push(physical.physical_handle);
    }

    paths
        .iter()
        .map(|path| {
            let monitor = monitors_by_source
                .get(path.source_name.as_str())
                .ok_or_else(|| TopologyError::MissingGdiMonitor(path.source_name.clone()))?;
            let physical = physical_by_monitor
                .get(&monitor.monitor_handle)
                .map(Vec::as_slice)
                .unwrap_or_default();
            if physical.len() > 1 {
                return Err(TopologyError::MultiplePhysicalMonitors {
                    source_name: path.source_name.clone(),
                    count: physical.len(),
                });
            }

            Ok(Association {
                source_name: path.source_name.clone(),
                target_device_path: path.target_device_path.clone(),
                monitor_handle: monitor.monitor_handle,
                physical_handle: physical.first().copied(),
            })
        })
        .collect()
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TopologyError {
    #[error("display source '{0}' has multiple active targets")]
    SourceHasMultipleTargets(String),
    #[error("display source '{0}' appears more than once in GDI enumeration")]
    DuplicateGdiSource(String),
    #[error("display source '{0}' has no matching GDI monitor")]
    MissingGdiMonitor(String),
    #[error("display source '{source_name}' exposes {count} physical monitors")]
    MultiplePhysicalMonitors { source_name: String, count: usize },
}
