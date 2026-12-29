use super::*;

fn mail(subject: &str, body: &str) -> Mail {
    Mail {
        subject: subject.into(),
        body: body.into(),
        ..Mail::default()
    }
}
fn code(subject: &str, body: &str) -> Result<String, &'static str> {
    code_in(&mail(subject, body)).map(|(code, _)| code)
}

#[test]
fn hosts_of_one_site_match_and_look_alikes_do_not() {
    for (sender, page) in [
        ("shop.example", "shop.example"),
        ("mail.shop.example", "shop.example"),
        ("shop.example", "app.shop.example"),
        ("shop.example", "www.shop.example"),
        ("mail.shop.co.uk", "www.shop.co.uk"),
        ("shop.co.uk", "login.shop.co.uk"),
    ] {
        assert_eq!(same_site(sender, page), Same::Yes, "{sender} {page}");
    }
    for (sender, page) in [
        ("other.example", "shop.example"),
        ("shop-example.com", "shop.example"),
        ("shop.example.evil.test", "shop.example"),
        ("evilshop.example", "shop.example"),
        ("shop.test", "shop.example"),
        ("a.co.uk", "b.co.uk"),
        ("a.github.io", "b.github.io"),
        ("github.io", "b.github.io"),
        ("192.0.2.1", "192.0.2.2"),
        ("example", "shop.example"),
        ("x.s3.amazonaws.com", "y.s3.amazonaws.com"),
        ("wordpress.com", "login.wordpress.com"),
        ("github.io", "app.github.io"),
    ] {
        assert_eq!(same_site(sender, page), Same::No, "{sender} {page}");
    }
    // A zone zptah has no list of, or two customers of one service: it does not guess.
    for (sender, page) in [
        ("a.com.zz", "b.com.zz"),
        ("victim.uk.com", "evil.uk.com"),
        ("victim.eu.org", "login.eu.org"),
        ("shop.example", "portal.shop.example"),
        ("forms.example", "evil.forms.example"),
        ("mail.shop.example", "app.shop.example"),
    ] {
        assert_eq!(same_site(sender, page), Same::Unknown, "{sender} {page}");
    }
}

#[test]
fn the_sender_is_a_plain_address_and_other_scripts_are_another_host() {
    assert_eq!(
        address_host("no-reply@Mail.Shop.example").as_deref(),
        Some("mail.shop.example")
    );
    // A Cyrillic letter: the host in punycode, which is no site of the page's.
    let odd = address_host("a@sh\u{43e}p.example").unwrap();
    assert!(odd.starts_with("xn--"), "{odd}");
    assert_eq!(same_site(&odd, "shop.example"), Same::No);
    for bad in [
        "",
        "shop.example",
        "@shop.example",
        "a@",
        "a@shop.example/evil.test",
        "a@b@shop.example",
        "a@shop.example:1",
        "a@localhost",
    ] {
        assert_eq!(address_host(bad), None, "{bad}");
    }
}

#[test]
fn a_gmail_id_tells_the_time_and_nothing_else_does() {
    let now = 1_798_516_581_910_u64;
    assert_eq!(gmail_time(&format!("{:x}", now << 20)), Some(now));
    for bad in ["", "zzzz", "12345", "ffffffffffffffff", "0000000000000001"] {
        assert_eq!(gmail_time(bad), None, "{bad}");
    }
}

#[test]
fn one_code_beside_its_word_is_found() {
    for (subject, body, want) in [
        ("Your code is 123456", "Welcome.", "123456"),
        ("Confirm your order", "123456 is your code", "123456"),
        (
            "Confirm",
            "Your verification code:\n\n123456\n\nIt ends in 10 minutes.",
            "123456",
        ),
        ("Confirm", "Your code is 123 456.", "123456"),
        (
            "Confirm",
            "Use code AB12-CD34 to go on. Order 99881122 was not made.",
            "AB12CD34",
        ),
        ("Xác nhận", "Mã xác nhận của bạn là 123456", "123456"),
        (
            "123456 is your code",
            "Your code is 123456. (c) 2026 Shop",
            "123456",
        ),
        (
            "Confirm",
            "Your code: 123456. Open https://shop.example/code/654321 or call +1-202-555-0100",
            "123456",
        ),
    ] {
        assert_eq!(code(subject, body), Ok(want.to_owned()), "{subject} {body}");
    }
}

#[test]
fn no_code_or_two_codes_are_not_guessed() {
    for (subject, body) in [
        ("Welcome", "Thank you for joining."),
        ("Order 123456", "Your order was sent."),
        ("Codes", "Your code is 123456.\nYour code is 654321."),
        ("Confirm", "Your code is $123456"),
    ] {
        assert!(code(subject, body).is_err(), "{subject} {body}");
    }
}

#[test]
fn pages_where_a_code_is_never_typed() {
    for url in [
        "http://shop.example/verify",
        "https://vietcombank.com.vn/verify",
        "https://www.paypal.com/verify",
        "https://shop.example/checkout/verify",
        "https://shop.example/reset-password",
        "https://shop.example/forgot-password/otp",
        "https://shop.example/settings/security/otp",
        "https://shop.example/account/2fa",
        "https://shop.example/account-recovery",
        "https://shop.example/#/forgot-password",
        "https://shop.example/#!/checkout/confirm",
        "https://accounts.google.com/signin",
        "https://docs.google.com/forms/x",
        "https://login.microsoftonline.com/x",
        "https://mail.proton.me/login",
        "not a url",
    ] {
        assert!(excluded_url(url), "{url}");
    }
    for url in [
        "https://shop.example/signup/verify",
        "https://shop.example/verify-otp",
        "https://shop.example/signup/otp?step=2",
        "https://app.shop.example/login/code",
        "https://shop.example/login?return_to=/orders",
        "https://shop.example/login?next=%2Fbilling",
        "https://shop.example/#/signup",
    ] {
        assert!(!excluded_url(url), "{url}");
    }
}

#[test]
fn texts_about_a_password_or_recovery_are_told_from_a_sign_up() {
    for text in [
        "Reset your password",
        "Forgot password",
        "Reset your Shop password",
        "Forgotten your password?",
        "Multi-factor authentication",
        "Turn on 2FA",
        "Two-step verification",
        "Your account recovery code",
        "Đặt lại mật khẩu",
        "Xác minh 2 bước",
    ] {
        assert!(excluded_text(text), "{text}");
    }
    for text in [
        "Verify your email",
        "Create your account",
        "Enter the code we sent to me@example.test",
        "Your verification code",
        "Xác nhận email của bạn",
    ] {
        assert!(!excluded_text(text), "{text}");
    }
    assert!(!excluded_label("Change email") && !excluded_label("Đổi email"));
    assert!(excluded_label("Change password") && excluded_label("Change email or password"));
    let advice = "Your code is 123456. If this wasn\u{2019}t you, change your password.";
    assert!(excluded_text(advice) && !excluded_text(&without_safety_advice(advice)));
    let change = "If you didn't request to change your password, ignore this mail.";
    assert!(excluded_text(&without_safety_advice(change)));
    let both = "If you didn't request a password reset, change your password.";
    assert!(excluded_text(&without_safety_advice(both)));
    let reset = "If you did not ask to reset your password, ignore this mail.";
    assert!(excluded_text(&without_safety_advice(reset)));
    assert!(says("A payment of 10 USD", &MONEY_PHRASES));
    assert!(says("Mã giao dịch", &MONEY_PHRASES));
    assert!(!says("Welcome to the shop", &MONEY_PHRASES));
}

#[test]
fn a_code_is_hidden_however_a_page_splits_it() {
    let all = spellings("123456");
    for shown in ["123456", "123 456", "123-456"] {
        assert!(all.iter().any(|s| s == shown), "{shown}");
    }
    assert_eq!(spellings("1234"), ["1234"]);
}
