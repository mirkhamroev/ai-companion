#[derive(Debug)]
pub enum Command {
    ADD {payload: String},
    TAKE,
    CONFIRM {job_id: u64}
}