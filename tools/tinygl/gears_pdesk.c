// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 SypherOne WAIC

/*
 * gears — демонстрация TinyGL в окне PDesk.
 *
 * Оригинальная программа Brian Paul (public domain), адаптирована для
 * Perfix: вместо GLX/UI используется контекст TinyGL и pdesk_draw_pixels().
 * Вращение останавливается клавишей Esc или закрытием окна.
 */

#include <math.h>
#include <stdlib.h>
#include <string.h>

#include <GL/gl.h>
#include <pdesk.h>
#include <tinygl.h>

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

/* Геометрия рамки окна PDesk (pdesk/src/window.rs). */
#define WINDOW_BORDER 2
#define WINDOW_PADDING 6
#define WINDOW_TITLE_HEIGHT 28
#define CONTENT_INSET_X (2 * (WINDOW_BORDER + WINDOW_PADDING))
#define CONTENT_INSET_Y (2 * WINDOW_BORDER + WINDOW_TITLE_HEIGHT + 2 * WINDOW_PADDING)

static void gear(GLfloat inner_radius, GLfloat outer_radius, GLfloat width,
                 GLint teeth, GLfloat tooth_depth) {
    GLint i;
    GLfloat r0, r1, r2;
    GLfloat angle, da;
    GLfloat u, v, len;

    r0 = inner_radius;
    r1 = outer_radius - tooth_depth / 2.0f;
    r2 = outer_radius + tooth_depth / 2.0f;

    da = 2.0f * (GLfloat)M_PI / teeth / 4.0f;

    glShadeModel(GL_FLAT);
    glNormal3f(0.0f, 0.0f, 1.0f);

    /* Передняя поверхность. */
    glBegin(GL_QUAD_STRIP);
    for (i = 0; i <= teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glVertex3f(r0 * cos(angle), r0 * sin(angle), width * 0.5f);
        glVertex3f(r1 * cos(angle), r1 * sin(angle), width * 0.5f);
        glVertex3f(r0 * cos(angle), r0 * sin(angle), width * 0.5f);
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), width * 0.5f);
    }
    glEnd();

    /* Передние боковины зубьев. */
    glBegin(GL_QUADS);
    da = 2.0f * (GLfloat)M_PI / teeth / 4.0f;
    for (i = 0; i < teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glVertex3f(r1 * cos(angle), r1 * sin(angle), width * 0.5f);
        glVertex3f(r2 * cos(angle + da), r2 * sin(angle + da), width * 0.5f);
        glVertex3f(r2 * cos(angle + 2 * da), r2 * sin(angle + 2 * da), width * 0.5f);
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), width * 0.5f);
    }
    glEnd();

    glNormal3f(0.0f, 0.0f, -1.0f);

    /* Задняя поверхность. */
    glBegin(GL_QUAD_STRIP);
    for (i = 0; i <= teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glVertex3f(r1 * cos(angle), r1 * sin(angle), -width * 0.5f);
        glVertex3f(r0 * cos(angle), r0 * sin(angle), -width * 0.5f);
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), -width * 0.5f);
        glVertex3f(r0 * cos(angle), r0 * sin(angle), -width * 0.5f);
    }
    glEnd();

    /* Задние боковины зубьев. */
    glBegin(GL_QUADS);
    da = 2.0f * (GLfloat)M_PI / teeth / 4.0f;
    for (i = 0; i < teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), -width * 0.5f);
        glVertex3f(r2 * cos(angle + 2 * da), r2 * sin(angle + 2 * da), -width * 0.5f);
        glVertex3f(r2 * cos(angle + da), r2 * sin(angle + da), -width * 0.5f);
        glVertex3f(r1 * cos(angle), r1 * sin(angle), -width * 0.5f);
    }
    glEnd();

    /* Наружные поверхности зубьев. */
    glBegin(GL_QUAD_STRIP);
    for (i = 0; i < teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glVertex3f(r1 * cos(angle), r1 * sin(angle), width * 0.5f);
        glVertex3f(r1 * cos(angle), r1 * sin(angle), -width * 0.5f);
        u = r2 * cos(angle + da) - r1 * cos(angle);
        v = r2 * sin(angle + da) - r1 * sin(angle);
        len = sqrt(u * u + v * v);
        u /= len;
        v /= len;
        glNormal3f(v, -u, 0.0f);
        glVertex3f(r2 * cos(angle + da), r2 * sin(angle + da), width * 0.5f);
        glVertex3f(r2 * cos(angle + da), r2 * sin(angle + da), -width * 0.5f);
        glNormal3f(cos(angle), sin(angle), 0.0f);
        glVertex3f(r2 * cos(angle + 2 * da), r2 * sin(angle + 2 * da), width * 0.5f);
        glVertex3f(r2 * cos(angle + 2 * da), r2 * sin(angle + 2 * da), -width * 0.5f);
        u = r1 * cos(angle + 3 * da) - r2 * cos(angle + 2 * da);
        v = r1 * sin(angle + 3 * da) - r2 * sin(angle + 2 * da);
        glNormal3f(v, -u, 0.0f);
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), width * 0.5f);
        glVertex3f(r1 * cos(angle + 3 * da), r1 * sin(angle + 3 * da), -width * 0.5f);
        glNormal3f(cos(angle), sin(angle), 0.0f);
    }

    glVertex3f(r1 * cos(0), r1 * sin(0), width * 0.5f);
    glVertex3f(r1 * cos(0), r1 * sin(0), -width * 0.5f);
    glEnd();

    glShadeModel(GL_SMOOTH);

    /* Внутренняя поверхность. */
    glBegin(GL_QUAD_STRIP);
    for (i = 0; i <= teeth; i++) {
        angle = i * 2.0f * (GLfloat)M_PI / teeth;
        glNormal3f(-cos(angle), -sin(angle), 0.0f);
        glVertex3f(r0 * cos(angle), r0 * sin(angle), -width * 0.5f);
        glVertex3f(r0 * cos(angle), r0 * sin(angle), width * 0.5f);
    }
    glEnd();
}

static GLfloat view_rotx = 20.0f;
static GLfloat view_roty = 30.0f;
static GLfloat view_rotz = 0.0f;
static GLint gear1;
static GLint gear2;
static GLint gear3;
static GLfloat angle = 0.0f;

static void draw(void) {
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);

    glPushMatrix();
    glRotatef(view_rotx, 1.0f, 0.0f, 0.0f);
    glRotatef(view_roty, 0.0f, 1.0f, 0.0f);
    glRotatef(view_rotz, 0.0f, 0.0f, 1.0f);

    glPushMatrix();
    glTranslatef(-3.0f, -2.0f, 0.0f);
    glRotatef(angle, 0.0f, 0.0f, 1.0f);
    glCallList(gear1);
    glPopMatrix();

    glPushMatrix();
    glTranslatef(3.1f, -2.0f, 0.0f);
    glRotatef(-2.0f * angle - 9.0f, 0.0f, 0.0f, 1.0f);
    glCallList(gear2);
    glPopMatrix();

    glPushMatrix();
    glTranslatef(-3.1f, 4.2f, 0.0f);
    glRotatef(-2.0f * angle - 25.0f, 0.0f, 0.0f, 1.0f);
    glCallList(gear3);
    glPopMatrix();

    glPopMatrix();
}

static void reshape(int width, int height) {
    GLfloat h = (GLfloat)height / (GLfloat)width;

    glViewport(0, 0, (GLint)width, (GLint)height);
    glMatrixMode(GL_PROJECTION);
    glLoadIdentity();
    glFrustum(-1.0, 1.0, -h, h, 5.0, 60.0);
    glMatrixMode(GL_MODELVIEW);
    glLoadIdentity();
    glTranslatef(0.0f, 0.0f, -40.0f);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
}

static void init(void) {
    static GLfloat pos[4] = {5.0f, 5.0f, 10.0f, 0.0f};
    static GLfloat red[4] = {0.8f, 0.1f, 0.0f, 1.0f};
    static GLfloat green[4] = {0.0f, 0.8f, 0.2f, 1.0f};
    static GLfloat blue[4] = {0.2f, 0.2f, 1.0f, 1.0f};

    glLightfv(GL_LIGHT0, GL_POSITION, pos);
    glEnable(GL_CULL_FACE);
    glEnable(GL_LIGHTING);
    glEnable(GL_LIGHT0);
    glEnable(GL_DEPTH_TEST);

    gear1 = glGenLists(1);
    glNewList(gear1, GL_COMPILE);
    glMaterialfv(GL_FRONT, GL_AMBIENT_AND_DIFFUSE, red);
    gear(1.0f, 4.0f, 1.0f, 20, 0.7f);
    glEndList();

    gear2 = glGenLists(1);
    glNewList(gear2, GL_COMPILE);
    glMaterialfv(GL_FRONT, GL_AMBIENT_AND_DIFFUSE, green);
    gear(0.5f, 2.0f, 2.0f, 10, 0.7f);
    glEndList();

    gear3 = glGenLists(1);
    glNewList(gear3, GL_COMPILE);
    glMaterialfv(GL_FRONT, GL_AMBIENT_AND_DIFFUSE, blue);
    gear(1.3f, 2.0f, 0.5f, 10, 0.7f);
    glEndList();

    glEnable(GL_NORMALIZE);
}

static int handle_key(int key) {
    switch (key) {
        case PDESK_KEY_UP:
            view_rotx += 5.0f;
            return 0;
        case PDESK_KEY_DOWN:
            view_rotx -= 5.0f;
            return 0;
        case PDESK_KEY_LEFT:
            view_roty += 5.0f;
            return 0;
        case PDESK_KEY_RIGHT:
            view_roty -= 5.0f;
            return 0;
        case 'z':
            view_rotz += 5.0f;
            return 0;
        case 'Z':
            view_rotz -= 5.0f;
            return 0;
        case PDESK_KEY_ESCAPE:
            return 1;
        default:
            return 0;
    }
}

int main(int argc, char **argv) {
    (void)argc;
    (void)argv;

    int screen_width = pdesk_screen_width();
    int screen_height = pdesk_screen_height();

    int window_width = screen_width - 16;
    if (window_width > 656) {
        window_width = 656;
    }
    if (window_width < 200) {
        window_width = 200;
    }

    int window_height = screen_height - 100;
    if (window_height > 524) {
        window_height = 524;
    }
    if (window_height < 200) {
        window_height = 200;
    }

    int content_width = (window_width - CONTENT_INSET_X) & ~3;
    int content_height = window_height - CONTENT_INSET_Y;

    if (content_width < 4) {
        content_width = 4;
    }
    if (content_height < 4) {
        content_height = 4;
    }

    if (pdesk_window_create(0, 0, window_width, window_height, "Gears") < 0) {
        return 1;
    }

    tgl_context *context = tgl_create(content_width, content_height);

    if (context == NULL) {
        pdesk_window_close();
        return 1;
    }

    pdesk_window_show();
    tgl_make_current(context);
    init();
    reshape(tgl_width(context), tgl_height(context));

    int running = 1;

    while (running) {
        pdesk_event event;

        angle += 1.5f;

        pdesk_begin_frame();
        draw();
        tgl_present(context);

        int result = pdesk_event_poll(&event, 20);

        if (result < 0) {
            break;
        }

        if (result > 0) {
            switch (event.kind) {
                case PDESK_EVENT_CLOSE:
                    running = 0;
                    break;
                case PDESK_EVENT_KEY_DOWN:
                    running = !handle_key(event.key);
                    break;
                case PDESK_EVENT_RESIZE: {
                    int new_width = event.width & ~3;
                    int new_height = event.height;

                    if (new_width >= 4 && new_height >= 4
                        && (new_width != tgl_width(context) || new_height != tgl_height(context))) {
                        if (tgl_resize(context, new_width, new_height) == 0) {
                            reshape(tgl_width(context), tgl_height(context));
                        }
                    }
                    break;
                }
                default:
                    break;
            }
        }
    }

    tgl_destroy(context);
    pdesk_window_close();
    return 0;
}
