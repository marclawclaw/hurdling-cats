#pragma once

#include "rep_hurdling_cats_ui_source.h"
#include "logos_module_context.h"

#include <QString>

// Here because Basecamp 0.4.2 hands a clicked basecamp:// link only to an app's backend, never to
// its QML. The QML of an app with one can't call modules, so its calls to the hub go through here too.
class HurdlingCatsUiBackend : public HurdlingCatsUiSimpleSource,
                              public LogosModuleContext
{
public:
    // Called by intents_module. The generated glue refuses anybody else.
    // The link stays until the QML takes it, as an app that the link starts has none yet.
    QString deliver(const QString& dispatch, const QString& intent,
                    const QString& paramsJson, const QString& requester);

    void linkTaken() override;
    // Any method of the hub. `answered` has its reply, or {"error":"unavailable"} if it gave none.
    void ask(int id, QString method, QString argsJson, int timeoutMs) override;

protected:
    void onContextReady() override;
    // The notifications go with the app. Its QML can't ask for that any more: its connection is closed by now.
    LogosShutdown aboutToUnload() override;
};
