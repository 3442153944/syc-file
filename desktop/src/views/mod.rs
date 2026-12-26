pub(crate) mod about;
pub(crate) mod dashboard;
pub(crate) mod menu;
#[cfg(test)]
mod ui_test;

pub(crate) fn model<T: Clone + 'static>(rows: Vec<T>) -> slint::ModelRc<T> {
    slint::ModelRc::new(slint::VecModel::from(rows))
}
