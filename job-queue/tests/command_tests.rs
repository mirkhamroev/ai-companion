use job_queue::command::{Command, ProtocolParser, Response};
use job_queue::job::Job;

#[test]
fn parse_add_preserves_the_payload() {
    let parsed = ProtocolParser::parse("add hello from the client".to_string());

    match parsed {
        Ok(Command::ADD { payload }) => assert_eq!(payload, "hello from the client"),
        other => panic!("expected ADD command, got {other:?}"),
    }
}

#[test]
fn parse_is_case_insensitive_and_trims_the_request() {
    let parsed = ProtocolParser::parse("  TAKE  \n".to_string());

    assert!(matches!(parsed, Ok(Command::TAKE)));
}

#[test]
fn parse_confirm_reads_a_numeric_job_id() {
    let parsed = ProtocolParser::parse("confirm 104".to_string());

    match parsed {
        Ok(Command::CONFIRM { job_id }) => assert_eq!(job_id, 104),
        other => panic!("expected CONFIRM command, got {other:?}"),
    }
}

#[test]
fn parse_confirm_rejects_a_non_numeric_job_id() {
    let parsed = ProtocolParser::parse("confirm abc".to_string());

    assert_eq!(
        parsed.unwrap_err(),
        "confirm requires a numeric job ID".to_string()
    );
}

#[test]
fn parse_rejects_empty_and_unknown_commands() {
    assert_eq!(
        ProtocolParser::parse("  \n".to_string()).unwrap_err(),
        "empty command"
    );
    assert_eq!(
        ProtocolParser::parse("launch".to_string()).unwrap_err(),
        "unknown command: launch"
    );
}

#[test]
fn response_formats_add_and_take_results() {
    assert_eq!(Response::Add { id: 100 }.wire_in(), "OK ADD 100\n");
    assert_eq!(Response::Taken(None).wire_in(), "OK EMPTY\n");

    let job = Job::new(100, "hello".to_string());
    assert_eq!(
        Response::Taken(Some(job)).wire_in(),
        "OK TAKEN 100 hello\n"
    );
}

#[test]
fn response_formats_confirmation_and_error_results() {
    assert_eq!(
        Response::Confirmed {
            job_id: 100,
            success: true,
        }
        .wire_in(),
        "OK CONFIRMED : 100, STATUS : true\n"
    );
    assert_eq!(
        Response::Confirmed {
            job_id: 100,
            success: false,
        }
        .wire_in(),
        "NOT CONFIRMED : 100, STATUS : false\n"
    );
    assert_eq!(
        Response::Error("bad request".to_string()).wire_in(),
        "ERR bad request\n"
    );
}
