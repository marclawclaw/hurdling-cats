#include "hurdling_cats_ui_backend.h"

#include "logos_sdk.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPointer>
#include <QTimer>

void HurdlingCatsUiBackend::onContextReady()
{
    auto& hub = modules().hurdling_cats_module;
    hub.onAdapters_changed([this]() { emit happened(QStringLiteral("adapters_changed"), QString()); });
    hub.onConversations_changed([this]() { emit happened(QStringLiteral("conversations_changed"), QString()); });
    hub.onChanged([this](const QString& place) { emit happened(QStringLiteral("changed"), place); });
    hub.onNotification_clicked([this](const QString& place) { emit happened(QStringLiteral("notification_clicked"), place); });
}

LogosShutdown HurdlingCatsUiBackend::aboutToUnload()
{
    modules().hurdling_cats_module.clear_notificationsAsync([this](QString) { unloadFinished(); }, Timeout(2000));
    return LogosShutdown::Asynchronous;
}

void HurdlingCatsUiBackend::ask(int id, QString method, QString argsJson, int timeoutMs)
{
    const QString hub = QStringLiteral("hurdling_cats_module");
    QPointer<HurdlingCatsUiBackend> self(this);
    modules().api->getClient(hub)->invokeRemoteMethodAsync(
        hub, method, QJsonDocument::fromJson(argsJson.toUtf8()).array().toVariantList(),
        LogosAPIClient::AsyncResultErrorCallback([self, id](QVariant reply, const logos::CallError& error) {
            if (self)
                emit self->answered(id, error.ok() && reply.typeId() == QMetaType::QString
                                            ? reply.toString() : QStringLiteral("{\"error\":\"unavailable\"}"));
        }),
        Timeout(timeoutMs));
}

QString HurdlingCatsUiBackend::deliver(const QString& dispatch, const QString& intent,
                                       const QString& paramsJson, const QString&)
{
    if (intent != QStringLiteral("chat.contact.add") && intent != QStringLiteral("chat.group.join"))
        return QStringLiteral("{\"ok\":false}");
    const QJsonObject asked{
        {QStringLiteral("intent"), intent},
        {QStringLiteral("params"), QJsonDocument::fromJson(paramsJson.toUtf8()).object()}};
    setLink(QString::fromUtf8(QJsonDocument(asked).toJson(QJsonDocument::Compact)));
    // intents_module takes the answer only once this has returned.
    QTimer::singleShot(0, this, [this, dispatch]() {
        modules().bind_intents(QStringLiteral("intents_module"))
            .respondAsync(dispatch, true, QStringLiteral("{}"), QString(), [](QString) {}, Timeout(10000));
    });
    return QStringLiteral("{\"ok\":true}");
}

void HurdlingCatsUiBackend::linkTaken()
{
    setLink(QString());
}
