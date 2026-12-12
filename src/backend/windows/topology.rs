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
    pub physical: PhysicalMonitor,
}

/// The physical monitor that belongs to a target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhysicalMonitor {
    Handle(usize),
    /// Windows reported none.
    Missing,
    /// The target shows a source that other targets show too (duplicate
    /// mode). Windows gives one physical monitor per target but doesn't say
    /// which is which, so none is used.
    Mirrored,
    /// Windows gives several physical monitors for the target's only source,
    /// and doesn't say which is the target's, so none is used.
    Ambiguous,
}

pub fn associate_topology(
    paths: &[PathRecord],
    gdi_monitors: &[GdiMonitorRecord],
    physical_handles: &[PhysicalHandleRecord],
) -> Result<Vec<Association>, TopologyError> {
    let mut targets_by_source = HashMap::<&str, usize>::new();
    for path in paths {
        *targets_by_source
            .entry(path.source_name.as_str())
            .or_default() += 1;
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
            let handles = physical_by_monitor
                .get(&monitor.monitor_handle)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let physical = if targets_by_source[path.source_name.as_str()] > 1 {
                PhysicalMonitor::Mirrored
            } else {
                match handles {
                    [] => PhysicalMonitor::Missing,
                    [handle] => PhysicalMonitor::Handle(*handle),
                    _ => PhysicalMonitor::Ambiguous,
                }
            };

            Ok(Association {
                source_name: path.source_name.clone(),
                target_device_path: path.target_device_path.clone(),
                monitor_handle: monitor.monitor_handle,
                physical,
            })
        })
        .collect()
}

/// A display target on one of the paths Windows knows, active or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetRecord {
    pub target_device_path: String,
    /// A display is connected to the target.
    pub available: bool,
    /// The path is part of the desktop.
    pub active: bool,
}

/// The indices of the targets that have a display connected but are on no
/// active path, one per target device path, since several paths can share
/// a target.
#[must_use]
pub fn inactive_targets(targets: &[TargetRecord]) -> Vec<usize> {
    let active = targets
        .iter()
        .filter(|target| target.active)
        .map(|target| target.target_device_path.as_str())
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    targets
        .iter()
        .enumerate()
        .filter(|(_, target)| {
            target.available
                && !active.contains(target.target_device_path.as_str())
                && seen.insert(target.target_device_path.as_str())
        })
        .map(|(index, _)| index)
        .collect()
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TopologyError {
    #[error("display source '{0}' appears more than once in GDI enumeration")]
    DuplicateGdiSource(String),
    #[error("display source '{0}' has no matching GDI monitor")]
    MissingGdiMonitor(String),
}
