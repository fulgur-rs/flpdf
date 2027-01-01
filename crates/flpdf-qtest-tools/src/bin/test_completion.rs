//! Port of qpdf 12.4.3's `qpdf/test_completion.cc`, the pty harness that
//! `completion.test` uses to drive bash and zsh completion of `qpdf` the way
//! a user at a terminal would.
//!
//! The comments, test-file format, timeouts, output and exit statuses follow
//! the C++ program. Error text from failing system calls follows
//! `QUtil::throw_system_error` (`"<description>: <strerror>"`).

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    eprintln!("completion testing is not available for Windows");
    // The test suite checks for this exit status to indicate that completion
    // tests should be skipped.
    std::process::ExitCode::from(3)
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    posix::main()
}

#[cfg(not(windows))]
mod posix {
    use std::collections::BTreeSet;
    use std::ffi::{CStr, CString};
    use std::io::Write;
    use std::process::ExitCode;

    const TEST_PROMPT: &str = "@TEST@";

    const BASH_INIT: &[&str] = &[
        "COMP_QUERY_ITEMS=0\n",
        "bind 'set page-completions off'\n",
        "bind 'set show-all-if-ambiguous on'\n",
        "bind 'set completion-query-items -1'\n",
        "bind 'set bell-style none'\n",
        "bind 'set completion-display-width 0'\n",
        "bind 'set colored-stats off'\n",
        "bind 'set colored-completion-prefix off'\n",
        "source <(qpdf --completion-bash)\n",
        "PS1=@TE''ST@\n",
    ];
    const ZSH_INIT: &[&str] = &[
        "autoload -U compinit && compinit -u\n",
        "zstyle ':completion:*' list-prompt ''\n",
        "unset zle_bracketed_paste\n",
        "setopt auto_list\n",
        "setopt glob_dots\n",
        "unsetopt list_ambiguous\n",
        "setopt nobeep\n",
        "unsetopt list_beep\n",
        "LINES=50000\n",
        "source <(qpdf --completion-zsh)\n",
        "PS1=@TE''ST@\n",
    ];

    // How many milliseconds to wait when we are not expecting additional data.
    const SHORT_TIMEOUT: i32 = 100;

    // How many milliseconds to wait when we are waiting for something that may
    // take a while.
    const LONG_TIMEOUT: i32 = 1000;

    /// qpdf's `std::runtime_error`, carried as its `what()` text.
    struct RuntimeError(String);

    type Result<T> = std::result::Result<T, RuntimeError>;

    /// `QUtil::throw_system_error`.
    fn system_error(description: &str) -> RuntimeError {
        let errno = std::io::Error::last_os_error();
        let message = unsafe { CStr::from_ptr(libc::strerror(errno.raw_os_error().unwrap_or(0))) };
        RuntimeError(format!("{description}: {}", message.to_string_lossy()))
    }

    /// `QUtil::os_wrapper`.
    fn os_wrapper(description: &str, status: libc::c_int) -> Result<libc::c_int> {
        if status == -1 {
            Err(system_error(description))
        } else {
            Ok(status)
        }
    }

    fn errno() -> libc::c_int {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    struct Descriptors {
        primary: libc::c_int,
        secondary: libc::c_int,
    }

    impl Descriptors {
        fn close_secondary(&mut self) {
            if self.secondary != -1 {
                unsafe { libc::close(self.secondary) };
                self.secondary = -1;
            }
        }
    }

    impl Drop for Descriptors {
        fn drop(&mut self) {
            if self.primary != -1 {
                unsafe { libc::close(self.primary) };
            }
            if self.secondary != -1 {
                unsafe { libc::close(self.secondary) };
            }
        }
    }

    // Keep the descriptors in their own struct so they are closed even if
    // opening the pair fails part way.
    fn pty_pair() -> Result<Descriptors> {
        let mut d = Descriptors {
            primary: -1,
            secondary: -1,
        };
        d.primary = os_wrapper("posix_openpt", unsafe {
            libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY)
        })?;
        os_wrapper("grantpt", unsafe { libc::grantpt(d.primary) })?;
        os_wrapper("unlockpt", unsafe { libc::unlockpt(d.primary) })?;
        let name = unsafe { libc::ptsname(d.primary) };
        if name.is_null() {
            return Err(system_error("ptsname"));
        }
        d.secondary = os_wrapper("open secondary pty", unsafe {
            libc::open(name, libc::O_RDWR)
        })?;

        // Set a large window size. This makes bash's readline behave better
        // with TERM=dumb, and it effectively bypasses zsh's built-in pager. We
        // also have a LINES statement the zsh init so that sourcing the init
        // in zsh also results in a bypassed pager.
        let ws = libc::winsize {
            ws_row: 50000,
            ws_col: 1000,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        os_wrapper("set TIOCWINSZ", unsafe {
            libc::ioctl(d.secondary, libc::TIOCSWINSZ as _, &ws)
        })?;
        Ok(d)
    }

    struct Output {
        value: String,
        wanted: bool,
    }

    #[derive(Default)]
    struct TestCase {
        name: String,
        command: String,
        end: String,
        out: Vec<Output>,
    }

    struct Harness {
        whoami: String,
        global_buf: Vec<u8>,
        errors: bool,
        debug: bool,
    }

    fn safe_read(fd: libc::c_int, buf: &mut [u8]) -> Result<usize> {
        loop {
            let len = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if len == -1 {
                match errno() {
                    libc::EINTR => continue,
                    // EIO on pty primary means the secondary side closed
                    libc::EIO => return Ok(0),
                    _ => return Err(system_error("read from pty")),
                }
            }
            return Ok(len as usize);
        }
    }

    fn safe_write(fd: libc::c_int, mut buf: &[u8]) -> Result<()> {
        while !buf.is_empty() {
            let n = unsafe { libc::write(fd, buf.as_ptr().cast(), buf.len()) };
            if n < 0 {
                if errno() == libc::EINTR {
                    continue;
                }
                return Err(system_error("write to pty"));
            }
            buf = &buf[n as usize..];
        }
        Ok(())
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        if needle.is_empty() {
            return Some(0);
        }
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    fn poll_one(fd: libc::c_int, timeout: i32) -> (libc::c_int, libc::c_short) {
        let mut fds = [libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        }];
        let ret = unsafe { libc::poll(fds.as_mut_ptr(), 1, timeout) };
        (ret, fds[0].revents)
    }

    fn is_space(byte: u8) -> bool {
        matches!(byte, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r')
    }

    fn lossy(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    impl Harness {
        fn chop_end(&mut self, end_text: &[u8]) -> Option<Vec<u8>> {
            let pos = find(&self.global_buf, end_text)?;
            let result = self.global_buf[..pos].to_vec();
            self.global_buf.drain(..pos + end_text.len());
            Some(result)
        }

        fn read_until(
            &mut self,
            pty: libc::c_int,
            end_text: &[u8],
            timeout: i32,
            timeout_factor: i32,
        ) -> Result<Vec<u8>> {
            let mut result;
            let mut buf = [0_u8; 1024];
            loop {
                result = self.chop_end(end_text);
                if result.is_some() {
                    break;
                }

                let (ret, revents) = poll_one(pty, timeout * timeout_factor);

                if ret == 0 {
                    // timeout
                    break;
                }

                if ret == -1 {
                    if errno() == libc::EINTR {
                        continue;
                    }
                    return Err(system_error("poll"));
                }

                if revents & (libc::POLLIN | libc::POLLHUP) != 0 {
                    let len = safe_read(pty, &mut buf)?;
                    if len > 0 {
                        if self.debug {
                            os_wrapper("stdout", unsafe {
                                libc::write(libc::STDOUT_FILENO, buf.as_ptr().cast(), len)
                                    as libc::c_int
                            })?;
                        }
                        self.global_buf.extend_from_slice(&buf[..len]);
                    } else {
                        break; // pty EOF means child side is gone
                    }
                }

                if revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                    break;
                }
            }
            result.ok_or_else(|| RuntimeError("didn't find end text".to_string()))
        }

        fn type_and_read_until(
            &mut self,
            pty: libc::c_int,
            text: &[u8],
            end_text: &[u8],
            timeout_factor: i32,
        ) -> Result<Vec<u8>> {
            let end = text
                .iter()
                .position(|byte| !(0x20..0x7f).contains(byte))
                .unwrap_or(text.len());
            let plain = &text[..end];
            safe_write(pty, text)?;
            if !plain.is_empty() {
                // Read and discard the echoed plain text part of the command.
                self.read_until(pty, plain, SHORT_TIMEOUT, timeout_factor)?;
            }
            self.read_until(pty, end_text, SHORT_TIMEOUT, timeout_factor)
        }

        fn input_ready(&self, pty: libc::c_int) -> Result<bool> {
            if !self.global_buf.is_empty() {
                return Ok(true);
            }

            loop {
                let (ret, _) = poll_one(pty, SHORT_TIMEOUT);
                if ret == 0 {
                    return Ok(false);
                }
                if ret == -1 {
                    if errno() == libc::EINTR {
                        continue;
                    }
                    return Err(system_error("poll"));
                }
                return Ok(true);
            }
        }

        fn error(&mut self, msg: &str) {
            self.errors = true;
            // Use stdout here since this is reporting test failures, not
            // program errors.
            println!("{msg}");
        }

        fn check_no_input(&mut self, pty: libc::c_int, place: &str) -> Result<bool> {
            if self.input_ready(pty)? {
                if self.global_buf.is_empty() {
                    let mut buf = [0_u8; 100];
                    let len = safe_read(pty, &mut buf)?;
                    if len > 0 {
                        self.global_buf.extend_from_slice(&buf[..len]);
                    }
                }
                let _ = std::io::stdout().flush();
                let mut stderr = std::io::stderr();
                let _ = stderr.write_all(b"available input: |");
                let _ = stderr.write_all(&self.global_buf);
                let _ = stderr.write_all(b"|\n");
                self.error(&format!("input is unexpectedly ready {place}"));
                return Ok(false);
            }
            Ok(true)
        }

        fn setup(
            &mut self,
            pty: libc::c_int,
            prompt: &str,
            init: &[&str],
            timeout_factor: i32,
        ) -> Result<()> {
            self.read_until(pty, prompt.as_bytes(), LONG_TIMEOUT, timeout_factor)?;
            for cmd in init {
                safe_write(pty, cmd.as_bytes())?;
            }
            self.read_until(pty, TEST_PROMPT.as_bytes(), LONG_TIMEOUT, timeout_factor)?;
            self.check_no_input(pty, "after setup")?;
            Ok(())
        }

        fn complete(
            &mut self,
            pty: libc::c_int,
            fragment: &str,
            expect_prompt: bool,
            extra: &str,
            timeout_factor: i32,
        ) -> Result<Vec<u8>> {
            let mut end_text = String::new();
            if expect_prompt {
                end_text.push_str(TEST_PROMPT);
                end_text.push_str(fragment);
            }
            let text = format!("{fragment}\t");
            end_text.push_str(extra);
            let mut out = Vec::new();
            match self.type_and_read_until(
                pty,
                text.as_bytes(),
                end_text.as_bytes(),
                timeout_factor,
            ) {
                Ok(read) => out = read,
                // Don't treat this as a fatal error; just try to resync below.
                Err(RuntimeError(what)) => {
                    self.error(&format!("while looking for {end_text}: {what}"));
                }
            }
            if !extra.is_empty() && out.starts_with(extra.as_bytes()) {
                // zsh echoes extra text before and after choices; bash only
                // echoes it after choices. If the shell expanded to the unique
                // prefix before choices, consume it so we don't see it in the
                // output as a separate word.
                out.drain(..extra.len());
            }
            self.check_no_input(pty, "after expected output")?;
            // send CTRL-U to clear the line. This can generate lots of spaces
            // and multiple prompt occurrences, so ignore its output.
            safe_write(pty, b"\x15")?;
            // Resync on a colon.
            self.type_and_read_until(pty, b":\n", TEST_PROMPT.as_bytes(), timeout_factor)?;
            if !self.check_no_input(pty, "after blank line")? {
                return Err(RuntimeError("unable to resync; bailing".to_string()));
            }
            Ok(out)
        }

        fn do_test(
            &mut self,
            pty: libc::c_int,
            shell: &str,
            test_case: &TestCase,
            timeout_factor: i32,
        ) -> Result<()> {
            // No output is issued for passing tests, so any output or error
            // results in a test failure.
            let mut extra = test_case.end.as_str();
            let mut expect_prompt = false;
            if let Some(rest) = extra.strip_prefix('@') {
                extra = rest;
                expect_prompt = true;
            }
            let raw_out = self.complete(
                pty,
                &test_case.command,
                expect_prompt,
                extra,
                timeout_factor,
            )?;
            let words = split_into_words(&raw_out);
            let mut wanted = BTreeSet::new();
            let mut not_wanted = BTreeSet::new();
            for out in &test_case.out {
                if out.wanted {
                    wanted.insert(out.value.as_bytes().to_vec());
                } else {
                    not_wanted.insert(out.value.as_bytes().to_vec());
                }
            }
            let mut passed = true;
            for word in &words {
                if not_wanted.contains(word) {
                    passed = false;
                    self.error(&format!(
                        "test {}: {} seen but not wanted",
                        test_case.name,
                        lossy(word)
                    ));
                }
            }
            for word in &wanted {
                if !words.contains(word) {
                    passed = false;
                    self.error(&format!(
                        "test {}: {} wanted but not seen",
                        test_case.name,
                        lossy(word)
                    ));
                }
            }
            if !passed {
                let mut stdout = std::io::stdout();
                let _ = write!(
                    stdout,
                    "--- test {} ({shell}) failed; output: ---\n|",
                    test_case.name
                );
                let _ = stdout.write_all(&raw_out);
                let _ = write!(stdout, "|\n\n--- test {} words ---\n", test_case.name);
                for w in &words {
                    let _ = stdout.write_all(w);
                    let _ = stdout.write_all(b"\n");
                }
                let _ = writeln!(stdout, "--- test {} end output ---", test_case.name);
            }
            Ok(())
        }

        fn parse_tests(&mut self, test_file: &str, shell: &str) -> Result<Vec<TestCase>> {
            // This is a relatively loose parser as it is only reading test
            // files that are part of the qpdf test suite. It doesn't have to
            // be super helpful to the user. It basically only ever parsers one
            // input file in its life. As such, we only parse enough to get
            // what we need out of a correct input file.
            let shell_out = format!("out-{shell}");
            let shell_end = format!("end-{shell}");
            let lines = read_lines_from_file(test_file)?;
            let mut cases: Vec<TestCase> = Vec::new();
            let mut cur = false;
            let mut accumulating = false;
            for (index, line) in lines.iter().enumerate() {
                let lineno = index + 1;
                if line.is_empty() {
                    // Blank lines separate test cases
                    if cur {
                        cur = false;
                        accumulating = false;
                    }
                    continue;
                }
                if line.starts_with('#') {
                    continue;
                }
                if let Some(sep) = line.find(':') {
                    accumulating = false;
                    if !cur {
                        cases.push(TestCase::default());
                        cur = true;
                    }
                    let case = cases.last_mut().expect("current test case");
                    let key = &line[..sep];
                    let mut value = &line[sep + 1..];
                    if let Some(pos) = value.find(|c| c != ' ') {
                        value = &value[pos..];
                    }
                    if key == "name" {
                        case.name = value.to_string();
                    } else if key == "cmd" {
                        case.command = value.to_string();
                    } else if key == shell_end || (key == "end" && case.end.is_empty()) {
                        // shell_end overrides end
                        case.end = value.to_string();
                    } else if key == shell_out || key == "out" {
                        // shell_out and out accumulate together
                        accumulating = true;
                    }
                } else if cur && line.starts_with(' ') {
                    if accumulating {
                        let mut rest = &line[1..];
                        let wanted = !(rest.len() > 1 && rest.starts_with('!'));
                        if !wanted {
                            rest = &rest[1..];
                        }
                        cases
                            .last_mut()
                            .expect("current test case")
                            .out
                            .push(Output {
                                value: rest.to_string(),
                                wanted,
                            });
                    }
                } else {
                    self.error(&format!(
                        "{test_file}:{lineno}: invalid syntax; see comments in test_completion.cc"
                    ));
                }
            }

            // Minimal validation
            let mut names = BTreeSet::new();
            for test_case in &cases {
                if test_case.name.is_empty() {
                    self.error("a test case is missing a name");
                } else {
                    if names.contains(&test_case.name) {
                        self.error(&format!("{} is duplicated as a test name", test_case.name));
                    }
                    names.insert(test_case.name.clone());
                }
                if test_case.end.starts_with('@') == test_case.out.is_empty() {
                    self.error(&format!(
                        "{}: out is required if and only if end starts with @",
                        test_case.name
                    ));
                }
            }
            if self.errors {
                return Err(RuntimeError(format!("errors parsing {test_file}")));
            }

            Ok(cases)
        }

        fn do_tests(
            &mut self,
            test_file: &str,
            shell: &str,
            shell_argv: &[&str],
            prompt: &str,
            init: &[&str],
            timeout_factor: i32,
        ) -> bool {
            let mut child_pid: libc::pid_t = 0;
            let result = (|| -> Result<()> {
                let tests = self.parse_tests(test_file, shell)?;
                if self.debug {
                    println!("-- BEGIN TESTS --");
                    for test_case in &tests {
                        println!("name: {}", test_case.name);
                        println!("cmd: {}", test_case.command);
                        println!("end: {}", test_case.end);
                        println!("out:");
                        for out in &test_case.out {
                            println!("  {} (wanted={})", out.value, u8::from(out.wanted));
                        }
                        println!();
                    }
                    println!("-- END TESTS --");
                }
                let mut pty = pty_pair()?;
                child_pid = start_shell(pty.primary, pty.secondary, shell_argv)?;
                pty.close_secondary();
                self.setup(pty.primary, prompt, init, timeout_factor)?;
                for test_case in &tests {
                    self.do_test(pty.primary, shell, test_case, timeout_factor)?;
                }
                Ok(())
            })();
            if let Err(RuntimeError(what)) = result {
                self.errors = true;
                let _ = std::io::stdout().flush();
                eprintln!("{}: ERROR: {what}", self.whoami);
            }
            // Kill child process if still running, but ignore any errors.
            if child_pid > 0 {
                unsafe { libc::kill(-child_pid, libc::SIGHUP) };
            }
            self.errors
        }
    }

    fn split_into_words(out: &[u8]) -> BTreeSet<Vec<u8>> {
        let mut words = BTreeSet::new();
        let mut i = 0;
        while i < out.len() {
            while i < out.len() && is_space(out[i]) {
                i += 1;
            }
            let start = i;
            while i < out.len() && !is_space(out[i]) {
                i += 1;
            }
            if i > start {
                let w = &out[start..i];
                if w != b"%" {
                    words.insert(w.to_vec());
                }
            }
        }
        words
    }

    /// `QUtil::read_lines_from_file` with `preserve_eol` false: lines lose
    /// their `\n` and a `\r` before it.
    fn read_lines_from_file(path: &str) -> Result<Vec<String>> {
        let bytes = std::fs::read(path).map_err(|error| {
            RuntimeError(format!(
                "open {path}: {}",
                error
                    .raw_os_error()
                    .map(|code| unsafe { CStr::from_ptr(libc::strerror(code)) }
                        .to_string_lossy()
                        .into_owned())
                    .unwrap_or_else(|| error.to_string())
            ))
        })?;
        let mut lines = Vec::new();
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let (line, next) = match rest.iter().position(|byte| *byte == b'\n') {
                Some(pos) => (&rest[..pos], &rest[pos + 1..]),
                None => (rest, &rest[rest.len()..]),
            };
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            lines.push(lossy(line));
            rest = next;
        }
        Ok(lines)
    }

    fn start_shell(
        primary: libc::c_int,
        secondary: libc::c_int,
        argv: &[&str],
    ) -> Result<libc::pid_t> {
        let args: Vec<CString> = argv
            .iter()
            .map(|arg| CString::new(*arg).expect("shell argument"))
            .collect();
        let mut arg_ptrs: Vec<*const libc::c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        arg_ptrs.push(std::ptr::null());
        let term = CString::new("TERM").expect("name");
        let dumb = CString::new("dumb").expect("value");
        match unsafe { libc::fork() } {
            0 => {}
            -1 => return Err(system_error("fork")),
            child_pid => return Ok(child_pid),
        }

        // child process
        unsafe {
            libc::setsid();
            libc::ioctl(secondary, libc::TIOCSCTTY as _, 0);

            libc::close(primary);
            libc::dup2(secondary, libc::STDIN_FILENO);
            libc::dup2(secondary, libc::STDOUT_FILENO);
            libc::dup2(secondary, libc::STDERR_FILENO);
            if secondary > libc::STDERR_FILENO {
                libc::close(secondary);
            }

            libc::setenv(term.as_ptr(), dumb.as_ptr(), 1);
            libc::execvp(arg_ptrs[0], arg_ptrs.as_ptr());
        }
        let message = unsafe { CStr::from_ptr(libc::strerror(errno())) };
        eprintln!("exec {} failed: {}", argv[0], message.to_string_lossy());
        unsafe { libc::_exit(2) }
    }

    fn usage(whoami: &str, s: &str) -> ! {
        eprintln!("{s}");
        eprintln!(
            "Usage: {whoami} --shell {{bash|zsh}} {{ --invoke | --init | --tests x }} [--debug]"
        );
        eprintln!(" --invoke -- print the command to start the shell");
        eprintln!(" --init -- print the commands to initialize the shell");
        eprintln!(" --tests test_file -- run tests from the given file");
        eprintln!("To test manually (or substitute zsh with bash below):");
        eprintln!("  eval $(test_completion --shell zsh --invoke)");
        eprintln!("  source <(test_completion --shell zsh --init)");
        let _ = std::io::stdout().flush();
        unsafe { libc::_exit(2) }
    }

    pub(super) fn main() -> ExitCode {
        let argv: Vec<String> = std::env::args().collect();
        let whoami = argv
            .first()
            .map(|arg0| arg0.rsplit('/').next().unwrap_or(arg0).to_string())
            .unwrap_or_default();

        let mut harness = Harness {
            whoami: whoami.clone(),
            global_buf: Vec::new(),
            errors: false,
            debug: false,
        };
        let mut test_file = None;
        let mut shell = None;
        let mut invoke = false;
        let mut init_mode = false;
        let mut arg = 1;
        while arg < argv.len() {
            match argv[arg].as_str() {
                "--debug" => harness.debug = true,
                "--invoke" => invoke = true,
                "--init" => init_mode = true,
                "--shell" => {
                    arg += 1;
                    if arg >= argv.len() {
                        usage(&whoami, "--shell requires an argument");
                    }
                    shell = Some(argv[arg].clone());
                }
                "--tests" => {
                    arg += 1;
                    if arg >= argv.len() {
                        usage(&whoami, "--tests requires an argument");
                    }
                    test_file = Some(argv[arg].clone());
                }
                other => usage(&whoami, &format!("unknown argument {other}")),
            }
            arg += 1;
        }

        let Some(shell) = shell else {
            usage(&whoami, "--shell is required");
        };
        if usize::from(test_file.is_some()) + usize::from(invoke) + usize::from(init_mode) != 1 {
            usage(
                &whoami,
                "exactly one of --test-file, --invoke, or --init is required",
            );
        }

        let (shell_argv, prompt, init): (&[&str], &str, &[&str]) = match shell.as_str() {
            "zsh" => (&["zsh", "-f"], "% ", ZSH_INIT),
            "bash" => (&["bash", "--noprofile", "--norc"], "$ ", BASH_INIT),
            _ => {
                eprintln!("unknown shell {shell}");
                std::process::exit(2);
            }
        };

        if invoke {
            println!("{}", shell_argv.join(" "));
        } else if init_mode {
            print!("{}", init.concat());
        } else if let Some(test_file) = test_file {
            let mut first = true;
            for timeout_factor in [1, 2, 5] {
                harness.errors = false;
                if first {
                    first = false;
                } else {
                    println!("*** retrying with longer timeout ***");
                }
                harness.errors =
                    harness.do_tests(&test_file, &shell, shell_argv, prompt, init, timeout_factor);
                if !harness.errors {
                    println!("All tests passed.");
                    break;
                }
            }
        }

        let _ = std::io::stdout().flush();
        if harness.errors {
            ExitCode::from(2)
        } else {
            ExitCode::from(0)
        }
    }
}
