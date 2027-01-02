use super::text::*;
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
    assert!(excluded_text(advice) && !excluded_text(&without_safety_advice(advice, "123456")));
    let change = "If you didn't request to change your password, ignore this mail.";
    assert!(excluded_text(&without_safety_advice(change, "123456")));
    let both = "If you didn't request a password reset, change your password.";
    assert!(excluded_text(&without_safety_advice(both, "123456")));
    let reset = "If you did not ask to reset your password, ignore this mail.";
    assert!(excluded_text(&without_safety_advice(reset, "123456")));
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

#[test]
fn a_route_that_lets_a_device_or_an_app_in_never_gets_a_code() {
    for url in [
        "https://shop.example/login/device",
        "https://shop.example/device",
        "https://shop.example/devices/new",
        "https://shop.example/deviceLogin",
        "https://shop.example/device_code/confirm",
        "https://shop.example/activate/tv",
        "https://shop.example/oauth/authorize?client_id=1",
        "https://shop.example/oauth2/consent",
        "https://shop.example/authorize-app",
        "https://shop.example/connect/app",
        "https://shop.example/apps/connect",
        "https://shop.example/link",
        "https://shop.example/en-us/link",
        "https://shop.example/tv",
        "https://shop.example/account/link-account",
        "https://shop.example/lien-ket-tai-khoan",
        "https://shop.example/kich-hoat-thiet-bi",
        "https://shop.example/enter?user_code=1",
        "https://shop.example/index.php?route=login/device",
        "https://shop.example/#/login/device",
        "https://device.shop.example/enter",
        "https://shop.example/login/%64evice",
        "https://shop.example/k%C3%ADch-ho%E1%BA%A1t-thi%E1%BA%BFt-b%E1%BB%8B",
        "https://shop.example/activate/account/device",
        "https://shop.example/activate/androidtv",
        "https://shop.example/fr/link",
        "https://shop.example/tv2",
        "https://shop.example/tvsignin",
        "https://shop.example/cli/login",
        "https://shop.example/auth/cli",
        "https://shop.example/reset%2Dp%61ssword",
        "https://shop.example/tv/activate",
        "https://shop.example/tv/code",
        "https://shop.example/tv/login",
        "https://shop.example/login/tv",
        "https://shop.example/en/tv/login",
        "https://tv.shop.example/enter",
        "https://tv.shop.example/vi/code",
    ] {
        assert!(excluded_url(url), "{url}");
    }
    for url in [
        "https://shop.example/account/activate",
        "https://shop.example/activate/account",
        "https://shop.example/activate-your-account",
        "https://shop.example/verify-email",
        "https://shop.example/magic-link",
        "https://shop.example/signup?device=phone&device_id=7",
        "https://shop.example/login?return_to=/login/device",
        "https://app.shop.example/signup/confirm",
        "https://shop.example/kich-hoat-tai-khoan",
        "https://tv.shop.example/signup",
        "https://tv.shop.example/login",
        "https://tv.shop.example/signup/code",
        "https://shop.example/tv-shows/signup",
    ] {
        assert!(!excluded_url(url), "{url}");
    }
    // A bare `/activate` is a TV's, unless the page says it activates the account.
    for (url, title, refused) in [
        ("https://shop.example/activate", "Enter the code", true),
        ("https://shop.example/vi/activate", "Shop", true),
        ("https://shop.example/#/activate", "Shop", true),
        ("https://shop.example/activate/roku", "Shop", true),
        ("https://shop.example/activate/account", "Shop", false),
        (
            "https://shop.example/activate",
            "Activate your account",
            false,
        ),
        (
            "https://shop.example/kich-hoat",
            "K\u{ed}ch ho\u{1ea1}t t\u{e0}i kho\u{1ea3}n",
            false,
        ),
        ("https://shop.example/account/activate", "Shop", false),
    ] {
        assert_eq!(activates_device(url, &[title]), refused, "{url} {title}");
    }
}

#[test]
fn texts_that_let_a_device_an_app_or_an_account_in_are_told_from_a_sign_up() {
    for text in [
        "Authorize your device",
        "Connect a device",
        "Activate your Shop TV",
        "Pair a new device",
        "Device activation",
        "Your device code",
        "Enter the code displayed on your TV",
        "New device authorization",
        "New device code",
        "Sign in to your TV",
        "Log in to Acme CLI",
        "Allow Acme to use your account",
        "Allow Acme access to your files",
        "Đăng nhập trên TV",
        "Cho phép Acme truy cập tài khoản của bạn",
        "Authorize application",
        "Connect an app",
        "Acme CI would like to access your account",
        "Authorize Acme CI to access your account",
        "Link your account",
        "Link your Google account",
        "Uỷ quyền thiết bị",
        "Kết nối thiết bị mới",
        "Kích hoạt thiết bị",
        "Mã thiết bị của bạn",
        "Kết nối ứng dụng",
        "Liên kết tài khoản",
        "Cấp quyền truy cập",
        "Enter the code on your TV screen",
        "Enter the code from your TV",
        "Enter the code shown in your terminal",
        "Enter the code displayed on the device",
        "Enter the code that is shown on the screen of your TV",
        "Enter the code you see on your smart TV",
        "Enter the code your TV is showing",
        "Enter your TV code",
        "Nhập mã trên màn hình TV",
        "Nhập mã từ TV của bạn",
        "Nhập mã hiển thị trên tivi",
        "Nhập mã hiển thị trong terminal",
        "Nhập mã hiển thị trên thiết bị",
        "Mã bạn thấy trên màn hình thiết bị",
        "Nhập mã 6 số hiển thị trên TV",
        "Nhập mã gồm 6 chữ số trên màn hình TV",
        "Nhập mã 6 chữ số hiển thị trên thiết bị",
        "Enter the code displayed by your TV",
        "Entering this code could allow someone else to access your account.",
        "Entering a code you did not request may allow others to access your account.",
        "Do not enter this code, it could allow someone else to access your account.",
        "Acme muốn truy cập tài khoản của bạn",
        "You can allow someone else to access your account with this code",
        "Enter the code to allow someone else to access your account",
    ] {
        assert!(lets_in(text), "{text}");
    }
    assert!(title_lets_in("Authorization request"));
    assert!(title_lets_in("Authorize Acme") && !lets_in("Authorize Acme"));
    for text in [
        "Activate your account",
        "Verify your email",
        "Confirm your email address",
        "Verify your email on this device",
        "We noticed a sign-in from a new device",
        "New device sign-in",
        "Remember this device",
        "This code will allow you to access your account",
        "Enter this code to grant access",
        "Authorization code",
        "I agree to allow Shop to use my data for marketing",
        "By signing up you allow us to use your data",
        "Click the link. Your account will be ready.",
        "Open the link in the app",
        "Continue with Google",
        "Create an account to get started",
        "Kích hoạt tài khoản của bạn",
        "Nhấp vào liên kết kích hoạt tài khoản",
        "Xác minh email của bạn",
        "Đăng nhập trên thiết bị mới",
        "Do not share it: it could allow someone else to access your account.",
        "Never share this code. Sharing it will allow others to access your account.",
        "Sharing this code may allow an attacker to access your account",
        "Never give this code to anyone. It could allow unauthorized access to your account",
        "Không chia sẻ mã: việc này có thể cho phép người khác truy cập tài khoản của bạn.",
        "If you want to access your account, enter the code",
        "Enter the code we sent to your device",
        "Enter the code from your email",
        "Nhập mã trong email",
        "Nhập mã chúng tôi đã gửi đến thiết bị của bạn",
    ] {
        assert!(!title_lets_in(text), "{text}");
    }
}

/// What `move_code` decides about a mail with this body.
fn mail_refused(body: &str) -> bool {
    let mail = mail("Your Shop code", body);
    let (code, around) = code_in(&mail).expect(body);
    mail_about(&mail, &code, &around) == LetsIn::Yes
}

#[test]
fn a_mail_that_lets_an_app_or_an_account_in_is_told_wherever_it_says_so() {
    let far = "Thank you for being with us. ".repeat(20);
    let about = |line: &str| {
        let text = format!("Your code is 123456.\n{far}\n{line}\nHelp | Unsubscribe");
        let mail = mail("Your Shop code", &text);
        let (code, around) = code_in(&mail).unwrap();
        mail_about(&mail, &code, &around)
    };
    for line in [
        "Acme wants to access your account",
        "Connect Acme app to your account",
        "Link your account with Acme",
        "Sign in to your TV",
        "Authorize the Acme app",
        "Allow Acme access to your files",
        "Use this code to connect an app.",
        "Enter the code shown on your TV.",
        "Approve access for Acme only if you started this.",
        "Acme muốn truy cập tài khoản của bạn",
        "Cho phép Acme truy cập tài khoản của bạn",
        "Liên kết tài khoản của bạn với Acme",
        "Đăng nhập trên TV",
        "Acme wants to access your account and will never post without asking.",
        "This will allow Acme to access your account at any time.",
        "You authorize Acme to access your account until you turn it off in settings.",
        "Cho phép Acme truy cập tài khoản của bạn bất cứ lúc nào",
        "Acme wants to access your account and you can revoke access at any time.",
        "Acme wants to access your account, and you can revoke access at any time.",
        "By continuing you authorize the Acme app to access your account, which you can revoke at any time in settings.",
    ] {
        assert_eq!(about(line), LetsIn::Yes, "{line}");
    }
    for line in [
        "Connect your devices and invite friends.",
        "We never ask you to link your account with an app.",
        "Connect your bank account to start saving.",
        "Do not share this code or use it on another site. It could allow someone else to access your account.",
        "Link your bank account and earn points.",
        "Connect your social accounts to find friends.",
        "Log in to Netflix on your TV to start watching.",
        "Connect your TV now, you can remove it later in settings.",
    ] {
        assert_eq!(about(line), LetsIn::Unsure, "{line}");
    }
    for line in [
        "Later you can link your account with Google.",
        "After signing up, you can connect your TV.",
        "You can connect your TV at any time in your settings.",
        "Sau này bạn có thể kết nối thiết bị trong cài đặt.",
        "Do not share it: it could allow someone else to access your account.",
        "Never share this code. It may allow others to access your account.",
        "We noticed a sign-in from a new device.",
        "Get the Shop app for your phone and TV.",
        "If you want to access your account, sign in at shop.example.",
        "You receive this mail because you have an account with Shop.",
    ] {
        assert_eq!(about(line), LetsIn::No, "{line}");
    }
}

#[test]
fn a_text_far_from_the_field_says_it_clearly_maybe_or_in_passing() {
    for text in [
        "Authorize your device only if you started this",
        "Enter the code shown on your TV",
        "Chỉ uỷ quyền thiết bị. Nhập mã trên màn hình TV.",
        "Acme wants to access your account",
        "Later this code will connect a device",
    ] {
        assert_eq!(anywhere(text), LetsIn::Yes, "{text}");
    }
    assert_eq!(anywhere("Connect your devices"), LetsIn::Unsure);
    assert_eq!(heading_lets_in("Connect your devices"), LetsIn::Unsure);
    assert_eq!(heading_lets_in("Authorize Acme"), LetsIn::Unsure);
    assert_eq!(
        heading_lets_in("Enter the code shown on your TV"),
        LetsIn::Yes
    );
    // Beside the field only what is in passing is left out.
    for kept in [
        "This will allow Acme to access your account at any time.",
        "You authorize Acme to access your account until you turn it off in settings.",
        "Connect your TV now, you can remove it later in settings.",
        "By continuing you authorize the Acme CLI to access your account, which you can revoke at any time in settings.",
        "Acme wants to access your account, and you can revoke access at any time.",
    ] {
        assert!(title_lets_in(&without_passing(&[kept.to_owned()])), "{kept}");
    }
    for text in [
        "You can connect your devices later in settings.",
        "We and our partners store and access information on a device.",
        "Remember this device",
        "Watch on your phone, tablet or TV.",
    ] {
        assert_eq!(anywhere(text), LetsIn::No, "{text}");
    }
}

#[test]
fn a_reset_mail_is_told_wherever_it_says_so() {
    let far = "Thank you for being with us. ".repeat(20);
    for body in [
        "Use code 123456 to reset your password, or contact us if this wasn't you.",
        "Use code 123456 to reset your password, or contact us if this wasn\u{2019}t you.",
        "To change your password enter code 123456, if this was not you ignore it.",
        "If this wasn't you, change your password with code 123456.",
        "Dùng mã 123456 để đặt lại mật khẩu, hoặc liên hệ chúng tôi nếu không phải bạn.",
        &format!("We received a request to reset your password. {far}\nYour code is 123456."),
        &format!("Reset your password\n{far}\nYour code is 123456."),
        &format!("Your code is 123456.\n{far}\nThis code will reset your Shop password."),
        &format!("Your code is 123456.\n{far}\nSomebody asked us, on the page of the shop, to reset\nyour password."),
        &format!("Chúng tôi nhận được yêu cầu đặt lại mật khẩu.\n{far}\nMã của bạn là 123456."),
        "123456 is your code.\nForgot your password? Enter the code above to choose a new one.",
        "123456 is your code.\nForgot your password?\nEnter the code above to choose a new one.",
        "Enter this code to set a new password: 123456",
        "Use code 123456 to create a new password.",
        "Dùng mã 123456 để lấy lại mật khẩu.",
        "Dùng mã 123456 để tạo mật khẩu mới.",
        "If this wasn't you, reset your password below:\n\n123456\nThis is your code.",
        "Didn't make this request? Reset your password now.\nYour code: 123456",
        "If you didn't request this, reset your password. Code: 123456",
        "Your code is 123456. If this wasn't you, ignore this request to reset your password.",
        "Your code is 123456. If this wasn't you, leave it, otherwise go on to reset your password.",
        &format!("Forgot your password?\n{far}\nYour code is 123456."),
        &format!("A request was received for me@shop.example to reset your password.\n{far}\nYour code is 123456."),
        "Your code is 123456. If you did not request this password reset, please contact support.",
        "Your code is 123456. If you didn't request this password change, contact us immediately.",
        "Your code is 123456. Didn't request this password reset? Contact us.",
        "Your code is 123456. You did not create a password when you joined, so please reset your password now.",
        "Your code is 123456. If you didn't request this, contact support to cancel the password reset.",
        "Your code is 123456. If you didn't request this code, your password change will not be completed.",
        "Your code is 123456. If you did not create a password when you joined, please reset your password now.",
        "Your code is 123456. If you didn't request this code, someone may be trying to reset your password.",
        "Your code is 123456. If you didn't request this, we will not reset your password.",
        "Your code is 123456. If you didn't request this, contact us to stop resetting your password.",
        "Your code is 123456. If you didn't make this request, someone may be trying to change your password.",
        "Your code is 123456. If you didn't request this, contact us to disable two-factor authentication.",
        "Mã của bạn là 123456. Nếu bạn không yêu cầu mã này, có người đang đổi mật khẩu của bạn.",
        "Your code is 123456. Forgot your password? No worries, just type it on the page.",
        "Your code is 123456. Forgot your password? It happens. Go back to the page to pick a new one.",
        "Mã của bạn là 123456. Nếu không phải bạn đặt lại mật khẩu, hãy liên hệ chúng tôi.",
        &format!("Enter the code below to reset your password and do not share it with anyone.\n{far}\nYour code is 123456."),
        // Money is no advice either.
        "Your code is 123456. If you didn't request this, contact us immediately to stop the payment.",
        "Your code is 123456. If you did not make this request, contact your bank to block the transaction.",
        "Mã của bạn là 123456. Nếu bạn không yêu cầu, liên hệ ngân hàng để hủy giao dịch.",
        &format!("Enter this code to authorize your device.\n{far}\nYour code is 123456."),
    ] {
        assert!(mail_refused(body), "{body}");
    }
}

#[test]
fn a_sign_up_mail_with_a_standard_footer_is_no_reset_mail() {
    let far = "Thank you for being with us. ".repeat(20);
    for footer in [
        "If this wasn't you, change your password.",
        "If this wasn\u{2019}t you, please reset your password and turn on two-factor authentication.",
        "If this wasn't you change your password immediately.",
        "Change your password if this wasn't you.",
        "Wasn't you? Change your password.",
        "If this wasn't you, we strongly recommend changing your password.",
        "If this wasn't you, you may want to change your password.",
        "If this wasn't you, click here to reset your password.",
        "If this wasn't you, log in and change your password.",
        "If this wasn't you, contact us and change your password.",
        "If this wasn't you, contact us immediately.",
        "Nếu không phải bạn, hãy nhanh chóng đổi mật khẩu.",
        "This code will allow you to access your account.",
        "If this wasn't you, please ignore this email or change your password.",
        "If this wasn't you, you can ignore this email, but we recommend that you change your password.",
        "If you didn't request this, ignore this email or change your password.",
        "If this wasn't you, click the link below to reset your password.",
        "If you didn't request this, change your password.",
        "If you didn't request this code, you can safely ignore this email.",
        "If you did not create an account, no further action is required.",
        "Forgot your password?",
        "You can change your password at any time in your settings.",
        "We will never ask you for your password.",
        "Later you can link your devices and invite friends.",
        "To reset your password, click here.",
        "Never share this code, even if someone asks to reset your password.",
        "Nếu không phải bạn, hãy đổi mật khẩu.",
        "Nếu bạn không yêu cầu mã này, hãy bỏ qua email này.",
    ] {
        for body in [
            format!("Welcome to Shop.\nActivate your account.\nYour code is 123456.\n{footer}"),
            format!("Your code is 123456.\n{far}\n{footer}\nHelp | Unsubscribe"),
        ] {
            // Far from the code a tip about the password is only that; beside it, it refuses.
            let tip = ["You can change", "To reset", "Never share", "Later you can"];
            if tip.iter().any(|t| footer.starts_with(t)) && !body.contains(&far) {
                continue;
            }
            assert!(!mail_refused(&body), "{body}");
        }
    }
}

#[test]
fn a_short_code_is_hidden_only_where_it_stands_alone() {
    let hide = |text: &str| scrub_code(text.into(), "1234", false);
    for text in [
        "[ref=e1234] price $12345",
        "- button \"Buy\" [ref=e1234]",
        "$1234 or $1234.50 or 1234 USD or 1,234 or 1234.5 or VND 1234 or 1234 \u{111}",
        "https://shop.example/item/1234?page=2",
        "https://shop.example/a?id=1234&b=1",
        "/orders/1234",
        "http://localhost:1234/ and shop.example:1234",
        "me.1234@shop.example",
        "555-1234 and SKU-1234 and x1234y and 91234",
    ] {
        assert_eq!(hide(text), text);
    }
    for (text, want) in [
        ("1234", "[vault value]"),
        ("Your code is 1234.", "Your code is [vault value]."),
        ("[ref=e4]: 1234", "[ref=e4]: [vault value]"),
        (
            "Is it 1234? Code:1234",
            "Is it [vault value]? Code:[vault value]",
        ),
        ("{\"v\":\"1234\"}", "{\"v\":\"[vault value]\"}"),
        ("code\\n1234\\nbye", "code\\n[vault value]\\nbye"),
        (
            "/verify/1234 ?code=1234",
            "/verify/[vault value] ?code=[vault value]",
        ),
        ("code_1234", "code_[vault value]"),
        ("%3Fcode%3D1234", "%3Fcode%3D[vault value]"),
        ("Code 1234/valid", "Code [vault value]/valid"),
        ("[1234,5678]", "[[vault value],5678]"),
        (
            "m\u{e3} \u{1f511}1234\u{1f511}",
            "m\u{e3} \u{1f511}[vault value]\u{1f511}",
        ),
        ("e1234 1234 1234", "e1234 [vault value] [vault value]"),
    ] {
        assert_eq!(hide(text), want);
    }
    // The logs show no address with the code either.
    assert_eq!(
        scrub_code("https://shop.example/a/1234 ref e1234".into(), "1234", true),
        "https://shop.example/a/[vault value] ref e1234"
    );
    assert_eq!(
        scrub_code(
            "https://shop.example/?next=%2Fa%2F1234".into(),
            "1234",
            true
        ),
        "https://shop.example/?next=%2Fa%2F[vault value]"
    );
    // A longer code is hidden everywhere, as before.
    assert_eq!(
        scrub_code("x123456y".into(), "123456", false),
        "x[vault value]y"
    );
}

#[test]
fn a_reminder_at_the_top_of_a_mail_is_no_reset() {
    assert!(!mail_refused(
        "Don't forget to verify!\nYour code is 123456."
    ));
}

#[test]
fn only_what_can_be_done_some_other_time_is_in_passing() {
    for text in [
        "Connect your TV to watch anytime, anywhere.",
        "Activate your device to start streaming anytime",
        "Connect your TV anytime.",
        "You can connect your TV to watch anytime.",
        "You can connect your TV at any time.",
        "Connect your TV at your convenience.",
        "Connect your TV to watch later.",
        "You can connect your TV to watch later.",
        "You can connect your TV now or later.",
        "You can connect your TV and watch later.",
        "You can connect your TV in settings to continue.",
        "Connect your TV in settings.",
        "Once you sign up connect your TV.",
        "After signing up, connect your TV.",
        "Connect your TV, you can rename it later.",
        "You can connect your TV from settings, enter the code below.",
        "You can connect another device in your account settings by entering it here.",
        "You can connect your TV in settings with a code.",
        "Bạn có thể kết nối TV trong cài đặt, nhập mã bên dưới.",
        "Kết nối TV để xem bất cứ lúc nào, ở bất cứ đâu.",
        "Kích hoạt thiết bị để bắt đầu xem bất kỳ lúc nào",
        "Bạn có thể kết nối TV để xem sau này.",
        "Kết nối thiết bị trong cài đặt.",
        "Sau khi đăng ký, hãy kết nối TV.",
    ] {
        assert!(anywhere(text) >= LetsIn::Unsure, "{text}");
        assert!(heading_lets_in(text) >= LetsIn::Unsure, "{text}");
        // Beside the field it stays, and is refused.
        assert!(
            title_lets_in(&without_passing(&[text.to_owned()])),
            "{text}"
        );
    }
    for text in [
        "You can connect your TV later.",
        "You can connect your TV at any time in settings.",
        "You can also link your account with Google later in your account settings.",
        "Later you can link your devices and invite friends.",
        "You can later connect your TV.",
        "Once you sign up you can connect your TV.",
        "After signing up, you can connect your TV.",
        "Bạn có thể kết nối TV sau.",
        "Bạn có thể kết nối thiết bị bất cứ lúc nào trong cài đặt.",
        "Sau này bạn có thể liên kết thiết bị.",
        "Sau khi đăng ký, bạn có thể kết nối TV.",
    ] {
        assert!(lets_in(text), "{text}");
        assert_eq!(anywhere(text), LetsIn::No, "{text}");
        assert_eq!(heading_lets_in(text), LetsIn::No, "{text}");
        assert_eq!(without_passing(&[text.to_owned()]), "", "{text}");
    }
}

#[test]
fn a_service_named_tv_is_told_from_a_tv() {
    for text in [
        "Verify your Pluto TV account",
        "Activate your Pluto TV account",
        "Your code from Pluto TV",
        "Your Pluto TV code is 123456",
        "Sign in to Pluto TV",
        "Log in to Pluto TV with your email",
        "Sign in to your Pluto TV account",
        "Đăng nhập vào Pluto TV",
        "Kích hoạt tài khoản Pluto TV",
    ] {
        assert!(!title_lets_in(text), "{text}");
    }
    assert!(!mail_refused(
        "Activate your Pluto TV account.\nYour code is 123456."
    ));
    for text in [
        "Activate your Pluto TV",
        "Activate your TV",
        "Connect your Pluto TV",
        "Link your Pluto TV account",
        "Sign in to your TV",
        "Sign in to your TV account",
        "Activate your Samsung TV account",
        "Activate your TV subscription",
        "Pair your Pluto TV profile",
        "Sign in to Bravia TV",
        "Log in to JVC TV",
        "Sign in to Dad's TV",
        "Your Bravia TV code is 123456",
        "Your hotel TV code",
        "Your code from Kitchen TV",
        "Get the code from Pluto TV",
        "Pair with the code from Pluto TV",
        "Link your Pluto TV code",
        "Sign in to Pluto TV with the code on the screen",
        "Sign in to Pluto TV with the PIN from your television",
        "Sign in to Pluto TV with the number your television shows",
        "Sign in to Pluto TV with your TV",
        "Sign in to your Pluto TV",
        "Sign in to Samsung TV",
        "Your Samsung TV code",
        "Your TV code",
        "Enter the code from Pluto TV",
        "Enter your Pluto TV code",
        "Enter the code on Pluto TV",
        "The code shown by Pluto TV",
        "Sign in to Pluto on your TV",
        "Đăng nhập vào TV",
        "Đăng nhập trên Pluto TV",
    ] {
        assert!(lets_in(text), "{text}");
    }
}

#[test]
fn a_cookie_banner_lets_nothing_in() {
    for text in [
        "We and our partners would like to access and store information on your device.",
        "We and our partners would like to store and access information on a device.",
        "Acme and its partners would like permission to store and/or access information on your device.",
        "We allow partners to access and store data on your device.",
        "Chúng tôi và đối tác muốn truy cập và lưu trữ thông tin trên thiết bị của bạn.",
    ] {
        assert_eq!(anywhere(text), LetsIn::No, "{text}");
        assert!(!title_lets_in(text), "{text}");
    }
    for text in [
        "Acme would like to access your account.",
        "Acme would like to access information on your device.",
        "Acme would like to access your account and to store and access information on your device.",
        "Acme wants to access and store information in your account.",
        "Acme would like to access and store data on your device and your account.",
        "Acme and its partners want access to your files. Acme wants to access and store information on your device and your account.",
        "Acme and its partners would like to access and store data on your device and your account.",
        "Acme muốn truy cập và lưu trữ dữ liệu trên thiết bị và tài khoản của bạn.",
    ] {
        assert_eq!(anywhere(text), LetsIn::Yes, "{text}");
    }
    for text in [
        "Allow Acme to access and store data on your device.",
        "Acme and its partners would like to access and store data on your device and your mailbox.",
        "Our partner Acme would like to access and store data on your device.",
        "Authorize Acme to access and store data on your computer.",
    ] {
        assert!(lets_in(text), "{text}");
        assert!(anywhere(text) >= LetsIn::Unsure, "{text}");
    }
}
