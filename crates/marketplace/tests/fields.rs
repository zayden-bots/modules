use marketplace::Problem;
use marketplace::fields::{
    Details,
    HAS_DRIVES,
    Kind,
    LOCAL_PICKUP,
    Payer,
    Terms,
    WIPED,
};

fn details() -> Details {
    Details {
        item: "RTX  3090\n24GB".to_owned(),
        condition: "Used for a year.\nNo faults. ".to_owned(),
        price: "600 EUR".to_owned(),
        country: "germany".to_owned(),
        ships_to: " EU ".to_owned(),
    }
}

#[test]
fn a_complete_form_is_tidied_up() {
    let checked = details().check(Kind::Sell).unwrap();

    assert_eq!(checked.item, "RTX 3090 24GB");
    assert_eq!(checked.condition, "Used for a year.\nNo faults.");
    assert_eq!(checked.country.code, "DE");
    assert_eq!(checked.ships_to.as_deref(), Some("EU"));
}

#[test]
fn empty_lines_cannot_push_the_post_out_of_view() {
    let long = Details {
        condition: format!("a{}b\r\n\r\nc", "\n \n".repeat(200)),
        ..details()
    };

    assert_eq!(long.check(Kind::Sell).unwrap().condition, "a\n\nb\n\nc");
}

#[test]
fn only_a_sale_needs_a_number_in_the_price() {
    let vague = Details { price: "make an offer".to_owned(), ..details() };

    assert_eq!(vague.check(Kind::Sell), Err(Problem::NoPrice));
    assert!(vague.check(Kind::Trade).is_ok());
    assert!(vague.check(Kind::Buy).is_ok());
}

#[test]
fn a_buy_post_has_no_ships_to() {
    let buy = Details { ships_to: String::new(), ..details() };

    assert_eq!(buy.check(Kind::Buy).unwrap().ships_to, None);
    assert_eq!(buy.check(Kind::Sell), Err(Problem::Blank("Ships to")));
}

#[test]
fn a_mistake_names_the_field_as_the_form_does() {
    let blank = Details { condition: " \n".to_owned(), ..details() };
    let email = Details { price: "50, me@example.com".to_owned(), ..details() };
    let phone = Details { condition: "+49 151 23456789".to_owned(), ..details() };

    assert_eq!(blank.check(Kind::Buy), Err(Problem::Blank("Condition accepted")));
    assert_eq!(email.check(Kind::Buy), Err(Problem::Email("Budget and currency")));
    assert_eq!(phone.check(Kind::Sell), Err(Problem::Phone("Condition and faults")));
}

#[test]
fn an_unknown_country_is_repeated_without_its_markdown() {
    let odd = Details { country: "[CA](x)".to_owned(), ..details() };
    let problem = odd.check(Kind::Sell).unwrap_err();

    assert_eq!(problem, Problem::UnknownCountry("[CA](x)".to_owned()));
    assert!(problem.to_string().contains(r"\[CA\]\(x\)"), "{problem}");
}

#[test]
fn drives_have_to_be_wiped() {
    assert_eq!(Terms::check(Some("buyer"), &[HAS_DRIVES]), Err(Problem::NotWiped));
    assert_eq!(
        Terms::check(Some("split"), &[HAS_DRIVES, WIPED, LOCAL_PICKUP]),
        Ok(Terms { payer: Payer::Split, local_pickup: true, has_drives: true })
    );
    assert_eq!(
        Terms::check(Some("pickup"), &[WIPED]),
        Ok(Terms { payer: Payer::Pickup, local_pickup: false, has_drives: false })
    );
}

#[test]
fn somebody_has_to_pay_for_shipping() {
    assert_eq!(Terms::check(None, &[]), Err(Problem::NoPayer));
    assert_eq!(Terms::check(Some("nobody"), &[]), Err(Problem::NoPayer));
}

#[test]
fn a_draft_survives_being_stored() {
    let stored = serde_json::to_value(details()).unwrap();

    assert_eq!(serde_json::from_value::<Details>(stored).unwrap(), details());
}
