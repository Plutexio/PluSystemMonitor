#pragma once

#include <QtCore/QRunnable>
#include <QtGui/QOpenGLContext>
#include <QtGui/QOpenGLFunctions>
#include <QtQml/QQmlApplicationEngine>
#include <QtQuick/QQuickWindow>

/// Tells the app's window what draws it, in its `glRenderer` property. Asked
/// on the render thread with Qt's own context, which is the one that counts,
/// once there is a first frame. Left empty when that isn't OpenGL.
inline void report_renderer(QQmlApplicationEngine &engine)
{
    for (QObject *root : engine.rootObjects()) {
        auto *window = qobject_cast<QQuickWindow *>(root);
        if (!window)
            continue;
        auto *job = QRunnable::create([window] {
            const auto *context = QOpenGLContext::currentContext();
            if (!context)
                return;
            const auto *name = reinterpret_cast<const char *>(context->functions()->glGetString(GL_RENDERER));
            QMetaObject::invokeMethod(
                window,
                [window, name = QString::fromUtf8(name)] { window->setProperty("glRenderer", name); },
                Qt::QueuedConnection);
        });
        window->scheduleRenderJob(job, QQuickWindow::BeforeSynchronizingStage);
    }
}
