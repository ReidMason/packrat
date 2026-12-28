use crate::ports::ReadinessPort;

pub async fn check_readiness(port: &dyn ReadinessPort) -> Result<(), String> {
    port.check_database().await
}
