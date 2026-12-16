/*
 * SPDX-License-Identifier: GPL-3.0-or-later
 * Copyright (C) 2026 SypherOne WAIC
 *
 * Минимальная POSIX-оболочка Perfix для ring 3.
 *
 * Поддерживает сценарии и `-c`, простые списки (`;`, `&&`, `||`),
 * конвейеры (`|`), перенаправления `<`, `>`, `>>`, кавычки и
 * подстановку `$VAR`/`$?`/`$$`, а также встроенные команды `cd`, `pwd`,
 * `echo`, `export`, `unset`, `exit`, `exec`, `:`, `true`, `false`.
 */

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#define LINE_LIMIT 1024
#define MAX_TOKENS 256
#define MAX_COMMANDS 16
#define MAX_ARGS 64
#define RAW_LIMIT 4096
#define EXPAND_LIMIT 8192

enum token_kind {
    TOK_WORD,
    TOK_PIPE,
    TOK_SEMI,
    TOK_AND,
    TOK_OR,
    TOK_LT,
    TOK_GT,
    TOK_APPEND,
    TOK_AMP
};

struct token {
    enum token_kind kind;
    char *text;
};

struct command {
    char *argv[MAX_ARGS];
    int argc;
    char *input_path;
    char *output_path;
    int output_append;
};

static struct token tokens[MAX_TOKENS];
static int token_count;
static char raw_words[RAW_LIMIT];
static size_t raw_len;

static char expanded[EXPAND_LIMIT];
static size_t expanded_len;

static struct command commands[MAX_COMMANDS];
static int command_count;

static int last_status;
static int shell_exit;
static int shell_exit_code;
static const char *shell_name = "sh";

static int is_blank(char c)
{
    return c == ' ' || c == '\t' || c == '\r';
}

static int is_operator(char c)
{
    return c == '|' || c == '&' || c == ';' || c == '<' || c == '>';
}

static int raw_put(char c)
{
    if (raw_len + 1 >= sizeof(raw_words)) {
        return 0;
    }

    raw_words[raw_len++] = c;
    return 1;
}

static int expand_put(char c)
{
    if (expanded_len + 1 >= sizeof(expanded)) {
        return 0;
    }

    expanded[expanded_len++] = c;
    return 1;
}

static int expand_number(int value)
{
    char digits[16];
    int count = 0;
    unsigned int number;

    if (value < 0) {
        if (!expand_put('-')) {
            return 0;
        }
        number = (unsigned int)(-(value + 1)) + 1U;
    } else {
        number = (unsigned int)value;
    }

    if (number == 0) {
        digits[count++] = '0';
    } else {
        while (number > 0 && count < (int)sizeof(digits)) {
            digits[count++] = (char)('0' + number % 10U);
            number /= 10U;
        }
    }

    while (count > 0) {
        count--;
        if (!expand_put(digits[count])) {
            return 0;
        }
    }

    return 1;
}

static int name_start(char c)
{
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_';
}

static int name_char(char c)
{
    return name_start(c) || (c >= '0' && c <= '9');
}

static int expand_variable(const char *raw, size_t length, size_t *index)
{
    size_t position = *index + 1;
    char name[128];
    const char *value = NULL;
    int braced = 0;

    if (position >= length) {
        *index = position;
        return expand_put('$');
    }

    if (raw[position] == '{') {
        braced = 1;
        position++;
    }

    if (position < length && raw[position] == '?') {
        position++;
        if (braced) {
            if (position >= length || raw[position] != '}') {
                return 0;
            }
            position++;
        }
        *index = position;
        return expand_number(last_status);
    }

    if (!braced && position < length && raw[position] == '$') {
        position++;
        *index = position;
        return expand_number(getpid());
    }

    if (!braced && position < length && raw[position] == '0') {
        position++;
        *index = position;
        for (size_t i = 0; shell_name[i] != '\0'; i++) {
            if (!expand_put(shell_name[i])) {
                return 0;
            }
        }
        return 1;
    }

    if (position >= length || !name_start(raw[position])) {
        *index = position;
        return expand_put('$');
    }

    size_t name_len = 0;
    while (position < length && name_char(raw[position])) {
        if (name_len + 1 >= sizeof(name)) {
            return 0;
        }
        name[name_len++] = raw[position++];
    }
    name[name_len] = '\0';

    if (braced) {
        if (position >= length || raw[position] != '}') {
            return 0;
        }
        position++;
    }

    value = getenv(name);
    if (value != NULL) {
        for (size_t i = 0; value[i] != '\0'; i++) {
            if (!expand_put(value[i])) {
                return 0;
            }
        }
    }

    *index = position;
    return 1;
}

/* Удаляет кавычки и экранирование, подставляет переменные. */
static int expand_word(const char *raw, char **out)
{
    size_t length = strlen(raw);
    size_t index = 0;
    int quote = 0;

    char *start = &expanded[expanded_len];

    while (index < length) {
        char c = raw[index];

        if (quote == '\'') {
            index++;
            if (c == '\'') {
                quote = 0;
            } else if (!expand_put(c)) {
                return 0;
            }
            continue;
        }

        if (quote == '"') {
            if (c == '"') {
                quote = 0;
                index++;
                continue;
            }
            if (c == '\\' && index + 1 < length) {
                char next = raw[index + 1];
                if (next == '"' || next == '\\' || next == '$' ||
                    next == '`') {
                    if (!expand_put(next)) {
                        return 0;
                    }
                    index += 2;
                    continue;
                }
            }
            if (c == '$') {
                if (!expand_variable(raw, length, &index)) {
                    return 0;
                }
                continue;
            }
            if (!expand_put(c)) {
                return 0;
            }
            index++;
            continue;
        }

        if (c == '\'') {
            quote = '\'';
            index++;
            continue;
        }
        if (c == '"') {
            quote = '"';
            index++;
            continue;
        }
        if (c == '\\') {
            index++;
            if (index < length) {
                if (!expand_put(raw[index])) {
                    return 0;
                }
                index++;
            }
            continue;
        }
        if (c == '$') {
            if (!expand_variable(raw, length, &index)) {
                return 0;
            }
            continue;
        }
        if (!expand_put(c)) {
            return 0;
        }
        index++;
    }

    if (quote != 0) {
        return 0;
    }
    if (!expand_put('\0')) {
        return 0;
    }

    *out = start;
    return 1;
}

static int add_token(enum token_kind kind, char *text)
{
    if (token_count >= MAX_TOKENS) {
        return 0;
    }

    tokens[token_count].kind = kind;
    tokens[token_count].text = text;
    token_count++;
    return 1;
}

/* Разбивает строку на слова и операторы, сохраняя исходные кавычки. */
static int tokenize(const char *line)
{
    size_t length = strlen(line);
    size_t index = 0;

    token_count = 0;
    raw_len = 0;

    while (index < length) {
        if (is_blank(line[index])) {
            index++;
            continue;
        }
        if (line[index] == '\n') {
            if (!add_token(TOK_SEMI, NULL)) {
                return 0;
            }
            index++;
            continue;
        }
        if (line[index] == '#') {
            while (index < length && line[index] != '\n') {
                index++;
            }
            continue;
        }

        char c = line[index];

        if (is_operator(c)) {
            if (c == '|' && index + 1 < length && line[index + 1] == '|') {
                if (!add_token(TOK_OR, NULL)) {
                    return 0;
                }
                index += 2;
            } else if (c == '&' && index + 1 < length &&
                       line[index + 1] == '&') {
                if (!add_token(TOK_AND, NULL)) {
                    return 0;
                }
                index += 2;
            } else if (c == '>' && index + 1 < length &&
                       line[index + 1] == '>') {
                if (!add_token(TOK_APPEND, NULL)) {
                    return 0;
                }
                index += 2;
            } else if (c == '|') {
                if (!add_token(TOK_PIPE, NULL)) {
                    return 0;
                }
                index++;
            } else if (c == ';') {
                if (!add_token(TOK_SEMI, NULL)) {
                    return 0;
                }
                index++;
            } else if (c == '&') {
                if (!add_token(TOK_AMP, NULL)) {
                    return 0;
                }
                index++;
            } else if (c == '<') {
                if (!add_token(TOK_LT, NULL)) {
                    return 0;
                }
                index++;
            } else if (c == '>') {
                if (!add_token(TOK_GT, NULL)) {
                    return 0;
                }
                index++;
            } else {
                return 0;
            }
            continue;
        }

        size_t start = raw_len;
        int in_word = 0;

        while (index < length) {
            c = line[index];

            if (is_blank(c) || c == '\n' || is_operator(c)) {
                break;
            }
            if (c == '\\') {
                if (!raw_put(c)) {
                    return 0;
                }
                index++;
                if (index < length) {
                    if (!raw_put(line[index])) {
                        return 0;
                    }
                    index++;
                }
                in_word = 1;
                continue;
            }
            if (c == '\'') {
                if (!raw_put(c)) {
                    return 0;
                }
                index++;
                while (index < length && line[index] != '\'') {
                    if (!raw_put(line[index])) {
                        return 0;
                    }
                    index++;
                }
                if (index >= length) {
                    return 0;
                }
                if (!raw_put(line[index])) {
                    return 0;
                }
                index++;
                in_word = 1;
                continue;
            }
            if (c == '"') {
                if (!raw_put(c)) {
                    return 0;
                }
                index++;
                while (index < length && line[index] != '"') {
                    if (line[index] == '\\' && index + 1 < length) {
                        if (!raw_put(line[index])) {
                            return 0;
                        }
                        index++;
                    }
                    if (!raw_put(line[index])) {
                        return 0;
                    }
                    index++;
                }
                if (index >= length) {
                    return 0;
                }
                if (!raw_put(line[index])) {
                    return 0;
                }
                index++;
                in_word = 1;
                continue;
            }

            if (!raw_put(c)) {
                return 0;
            }
            index++;
            in_word = 1;
        }

        if (!in_word) {
            return 0;
        }
        if (!raw_put('\0')) {
            return 0;
        }
        if (!add_token(TOK_WORD, &raw_words[start])) {
            return 0;
        }
    }

    return 1;
}

static int is_builtin(const char *name)
{
    return strcmp(name, "cd") == 0 || strcmp(name, "pwd") == 0 ||
           strcmp(name, "echo") == 0 || strcmp(name, "exit") == 0 ||
           strcmp(name, "exec") == 0 || strcmp(name, "export") == 0 ||
           strcmp(name, "unset") == 0 || strcmp(name, ":") == 0 ||
           strcmp(name, "true") == 0 || strcmp(name, "false") == 0;
}

static int run_builtin(int argc, char *const argv[])
{
    const char *name = argv[0];

    if (strcmp(name, ":") == 0 || strcmp(name, "true") == 0) {
        return 0;
    }
    if (strcmp(name, "false") == 0) {
        return 1;
    }
    if (strcmp(name, "echo") == 0) {
        int newline = 1;
        int first = 1;

        if (argc > 1 && strcmp(argv[1], "-n") == 0) {
            newline = 0;
            argv++;
            argc--;
        }

        for (int i = 1; i < argc; i++) {
            if (!first) {
                printf(" ");
            }
            printf("%s", argv[i]);
            first = 0;
        }
        if (newline) {
            printf("\n");
        }
        return 0;
    }
    if (strcmp(name, "pwd") == 0) {
        char buffer[512];

        if (getcwd(buffer, sizeof(buffer)) == NULL) {
            fprintf(stderr, "sh: pwd: %s\n", strerror(errno));
            return 1;
        }
        printf("%s\n", buffer);
        return 0;
    }
    if (strcmp(name, "cd") == 0) {
        const char *target = argc > 1 ? argv[1] : getenv("HOME");

        if (target == NULL || target[0] == '\0') {
            target = "/";
        }
        if (chdir(target) != 0) {
            fprintf(stderr, "sh: cd: %s: %s\n", target, strerror(errno));
            return 1;
        }
        return 0;
    }
    if (strcmp(name, "exit") == 0) {
        int code = argc > 1 ? atoi(argv[1]) : last_status;

        shell_exit = 1;
        shell_exit_code = code & 0xff;
        return shell_exit_code;
    }
    if (strcmp(name, "export") == 0) {
        for (int i = 1; i < argc; i++) {
            char *equals = strchr(argv[i], '=');

            if (equals != NULL) {
                *equals = '\0';
                if (setenv(argv[i], equals + 1, 1) != 0) {
                    fprintf(stderr, "sh: export: %s\n", strerror(errno));
                    *equals = '=';
                    return 1;
                }
                *equals = '=';
            }
        }
        return 0;
    }
    if (strcmp(name, "unset") == 0) {
        for (int i = 1; i < argc; i++) {
            if (unsetenv(argv[i]) != 0) {
                fprintf(stderr, "sh: unset: %s\n", strerror(errno));
                return 1;
            }
        }
        return 0;
    }
    if (strcmp(name, "exec") == 0) {
        if (argc == 1) {
            return 0;
        }

        execvp(argv[1], &argv[1]);
        int code = errno == ENOENT ? 127 : 126;
        fprintf(stderr, "sh: %s: %s\n", argv[1], strerror(errno));
        return code;
    }

    return 127;
}

static void print_redirection_error(const char *path)
{
    fprintf(stderr, "sh: %s: %s\n", path, strerror(errno));
}

static int apply_redirections(const struct command *cmd)
{
    if (cmd->input_path != NULL) {
        int fd = open(cmd->input_path, O_RDONLY);
        if (fd < 0) {
            print_redirection_error(cmd->input_path);
            return -1;
        }
        if (dup2(fd, STDIN_FILENO) < 0) {
            print_redirection_error(cmd->input_path);
            close(fd);
            return -1;
        }
        if (fd != STDIN_FILENO) {
            close(fd);
        }
    }

    if (cmd->output_path != NULL) {
        int flags = O_WRONLY | O_CREAT |
                    (cmd->output_append ? O_APPEND : O_TRUNC);
        int fd = open(cmd->output_path, flags, 0666);
        if (fd < 0) {
            print_redirection_error(cmd->output_path);
            return -1;
        }
        if (dup2(fd, STDOUT_FILENO) < 0) {
            print_redirection_error(cmd->output_path);
            close(fd);
            return -1;
        }
        if (fd != STDOUT_FILENO) {
            close(fd);
        }
    }

    return 0;
}

struct saved_fds {
    int input;
    int output;
};

static int save_redirections(const struct command *cmd, struct saved_fds *saved)
{
    saved->input = -1;
    saved->output = -1;

    if (cmd->input_path != NULL) {
        saved->input = dup(STDIN_FILENO);
        if (saved->input < 0) {
            return -1;
        }
    }
    if (cmd->output_path != NULL) {
        saved->output = dup(STDOUT_FILENO);
        if (saved->output < 0) {
            if (saved->input >= 0) {
                close(saved->input);
            }
            return -1;
        }
    }
    return 0;
}

static void restore_redirections(struct saved_fds *saved)
{
    if (saved->input >= 0) {
        dup2(saved->input, STDIN_FILENO);
        close(saved->input);
    }
    if (saved->output >= 0) {
        dup2(saved->output, STDOUT_FILENO);
        close(saved->output);
    }
}

static void child_run(const struct command *cmd)
{
    if (apply_redirections(cmd) != 0) {
        _exit(1);
    }

    if (is_builtin(cmd->argv[0])) {
        _exit(run_builtin(cmd->argc, cmd->argv));
    }

    execvp(cmd->argv[0], cmd->argv);
    int code = errno == ENOENT ? 127 : 126;
    fprintf(stderr, "sh: %s: %s\n", cmd->argv[0], strerror(errno));
    _exit(code);
}

static int wait_for(pid_t pid)
{
    int status = 0;

    for (;;) {
        pid_t result = waitpid(pid, &status, 0);
        if (result == pid) {
            return status;
        }
        if (result < 0 && errno == EINTR) {
            continue;
        }
        return 1 << 8;
    }
}

static int status_code(int status)
{
    if (WIFEXITED(status)) {
        return WEXITSTATUS(status);
    }
    if (WIFSIGNALED(status)) {
        return 128 + WTERMSIG(status);
    }
    return 1;
}

static int execute_pipeline(int background)
{
    if (command_count == 0) {
        return 0;
    }

    if (command_count == 1) {
        struct command *cmd = &commands[0];

        if (cmd->argc == 0) {
            struct saved_fds saved;
            if (save_redirections(cmd, &saved) != 0) {
                return 1;
            }
            int result = apply_redirections(cmd) == 0 ? 0 : 1;
            restore_redirections(&saved);
            return result;
        }

        if (is_builtin(cmd->argv[0])) {
            struct saved_fds saved;
            if (save_redirections(cmd, &saved) != 0) {
                return 1;
            }
            if (apply_redirections(cmd) != 0) {
                restore_redirections(&saved);
                return 1;
            }
            int result = run_builtin(cmd->argc, cmd->argv);
            restore_redirections(&saved);
            return result & 0xff;
        }

        pid_t pid = fork();
        if (pid < 0) {
            fprintf(stderr, "sh: fork: %s\n", strerror(errno));
            return 1;
        }
        if (pid == 0) {
            child_run(cmd);
        }
        if (background) {
            return 0;
        }
        return status_code(wait_for(pid));
    }

    int pipes[MAX_COMMANDS - 1][2];
    int created = 0;
    pid_t pids[MAX_COMMANDS];

    for (int i = 0; i < command_count - 1; i++) {
        if (pipe(pipes[i]) != 0) {
            fprintf(stderr, "sh: pipe: %s\n", strerror(errno));
            for (int j = 0; j < created; j++) {
                close(pipes[j][0]);
                close(pipes[j][1]);
            }
            return 1;
        }
        created++;
    }

    for (int i = 0; i < command_count; i++) {
        pids[i] = fork();
        if (pids[i] < 0) {
            fprintf(stderr, "sh: fork: %s\n", strerror(errno));
            for (int j = 0; j < created; j++) {
                close(pipes[j][0]);
                close(pipes[j][1]);
            }
            for (int j = 0; j < i; j++) {
                wait_for(pids[j]);
            }
            return 1;
        }
        if (pids[i] == 0) {
            if (i > 0 && dup2(pipes[i - 1][0], STDIN_FILENO) < 0) {
                _exit(1);
            }
            if (i + 1 < command_count &&
                dup2(pipes[i][1], STDOUT_FILENO) < 0) {
                _exit(1);
            }
            for (int j = 0; j < created; j++) {
                if (pipes[j][0] > STDERR_FILENO) {
                    close(pipes[j][0]);
                }
                if (pipes[j][1] > STDERR_FILENO) {
                    close(pipes[j][1]);
                }
            }
            child_run(&commands[i]);
        }
    }

    for (int j = 0; j < created; j++) {
        close(pipes[j][0]);
        close(pipes[j][1]);
    }

    if (background) {
        return 0;
    }

    int last = 1 << 8;
    for (int i = 0; i < command_count; i++) {
        int status = wait_for(pids[i]);
        if (i + 1 == command_count) {
            last = status;
        }
    }
    return status_code(last);
}

static void reset_command(struct command *cmd)
{
    cmd->argc = 0;
    cmd->input_path = NULL;
    cmd->output_path = NULL;
    cmd->output_append = 0;
    for (int i = 0; i < MAX_ARGS; i++) {
        cmd->argv[i] = NULL;
    }
}

static int build_command(int start, int end)
{
    if (command_count >= MAX_COMMANDS) {
        return 0;
    }

    struct command *cmd = &commands[command_count];
    reset_command(cmd);

    for (int i = start; i < end; i++) {
        enum token_kind kind = tokens[i].kind;

        if (kind == TOK_WORD) {
            if (cmd->argc + 1 >= MAX_ARGS) {
                fprintf(stderr, "sh: too many arguments\n");
                return 0;
            }
            char *word = NULL;
            if (!expand_word(tokens[i].text, &word)) {
                fprintf(stderr, "sh: expansion failed\n");
                return 0;
            }
            cmd->argv[cmd->argc++] = word;
            continue;
        }

        if (kind == TOK_LT || kind == TOK_GT || kind == TOK_APPEND) {
            if (i + 1 >= end || tokens[i + 1].kind != TOK_WORD) {
                fprintf(stderr, "sh: missing redirection target\n");
                return 0;
            }
            char *path = NULL;
            if (!expand_word(tokens[i + 1].text, &path)) {
                fprintf(stderr, "sh: expansion failed\n");
                return 0;
            }
            if (kind == TOK_LT) {
                cmd->input_path = path;
            } else {
                cmd->output_path = path;
                cmd->output_append = kind == TOK_APPEND;
            }
            i++;
            continue;
        }

        fprintf(stderr, "sh: syntax error\n");
        return 0;
    }

    if (cmd->argc == 0 && cmd->input_path == NULL &&
        cmd->output_path == NULL) {
        fprintf(stderr, "sh: syntax error\n");
        return 0;
    }

    cmd->argv[cmd->argc] = NULL;
    command_count++;
    return 1;
}

static int execute_pipeline_range(int start, int end, int background)
{
    expanded_len = 0;
    command_count = 0;

    int segment = start;
    for (int i = start; i <= end; i++) {
        if (i == end || tokens[i].kind == TOK_PIPE) {
            if (i == segment) {
                fprintf(stderr, "sh: syntax error near pipe\n");
                return 2;
            }
            if (!build_command(segment, i)) {
                return 2;
            }
            segment = i + 1;
        }
    }

    return execute_pipeline(background);
}

static int is_control(enum token_kind kind)
{
    return kind == TOK_SEMI || kind == TOK_AND || kind == TOK_OR ||
           kind == TOK_AMP;
}

static int execute_line(const char *line)
{
    if (!tokenize(line)) {
        fprintf(stderr, "sh: syntax error\n");
        last_status = 2;
        return last_status;
    }

    int index = 0;
    int pending = 0; /* 1: run if status==0, 2: run if status!=0 */
    int had_item = 0;

    while (index < token_count) {
        int end = index;
        while (end < token_count && !is_control(tokens[end].kind)) {
            end++;
        }

        enum token_kind op = end < token_count ? tokens[end].kind : TOK_SEMI;

        if (end == index) {
            if (op == TOK_AMP) {
                fprintf(stderr, "sh: background jobs are not supported\n");
            } else {
                fprintf(stderr, "sh: syntax error\n");
            }
            last_status = 2;
            return last_status;
        }

        int run = 1;
        if (pending == 1 && last_status != 0) {
            run = 0;
        } else if (pending == 2 && last_status == 0) {
            run = 0;
        }

        if (run) {
            if (op == TOK_AMP) {
                fprintf(stderr, "sh: background jobs are not supported\n");
                last_status = 2;
                return last_status;
            }
            last_status =
                execute_pipeline_range(index, end, 0) & 0xff;
            had_item = 1;
        }

        if (shell_exit) {
            break;
        }

        if (op == TOK_SEMI) {
            pending = 0;
        } else if (op == TOK_AND) {
            pending = 1;
        } else if (op == TOK_OR) {
            pending = 2;
        } else if (op == TOK_AMP) {
            pending = 0;
        }

        index = end + 1;
        if ((op == TOK_AND || op == TOK_OR) && index >= token_count) {
            fprintf(stderr, "sh: syntax error: missing command\n");
            last_status = 2;
            break;
        }
    }

    (void)had_item;
    return last_status;
}

static int read_line(int fd, char *buffer, size_t size)
{
    size_t length = 0;
    int got = 0;

    while (length + 1 < size) {
        char byte = 0;
        ssize_t result = read(fd, &byte, 1);

        if (result < 0) {
            if (errno == EINTR) {
                continue;
            }
            return -1;
        }
        if (result == 0) {
            if (!got) {
                return 0;
            }
            break;
        }
        got = 1;
        if (byte == '\n') {
            break;
        }
        if (byte == '\r') {
            continue;
        }
        buffer[length++] = byte;
    }

    while (length + 1 >= size) {
        char discard = 0;
        ssize_t result = read(fd, &discard, 1);

        if (result <= 0 || discard == '\n') {
            break;
        }
    }

    buffer[length] = '\0';
    return 1;
}

static int run_stream(int fd, int interactive)
{
    char line[LINE_LIMIT];

    for (;;) {
        if (interactive) {
            printf(getuid() == 0 ? "# " : "$ ");
        }

        int result = read_line(fd, line, sizeof(line));
        if (result < 0) {
            fprintf(stderr, "sh: read: %s\n", strerror(errno));
            return 1;
        }
        if (result == 0) {
            break;
        }

        execute_line(line);
        if (shell_exit) {
            break;
        }
    }

    return shell_exit ? shell_exit_code : last_status;
}

int main(int argc, char **argv)
{
    if (argc > 0 && argv[0] != NULL) {
        shell_name = argv[0];
    }

    if (argc >= 2 && strcmp(argv[1], "-c") == 0) {
        if (argc < 3) {
            fprintf(stderr, "sh: -c requires a command\n");
            return 2;
        }
        execute_line(argv[2]);
        return shell_exit ? shell_exit_code : last_status;
    }

    if (argc >= 2) {
        int fd = open(argv[1], O_RDONLY);
        if (fd < 0) {
            fprintf(stderr, "sh: %s: %s\n", argv[1], strerror(errno));
            return 127;
        }
        int result = run_stream(fd, 0);
        close(fd);
        return result;
    }

    return run_stream(STDIN_FILENO, 1);
}
