143 OCTAGON LITE 0.5 / Windows x64
Закрой предыдущую версию. Запусти EXE. Проверь папку Aimbeast или выбери Trainer\Statistics. Вставь токен Octagon Sync из «Мой бой». Нажми «Подключить». Оставь окно открытым.
Клиент передаёт на сервер 143 полные JSON истории тасков боя до 128 КиБ. Зачёт зависит от настроек сервера. При каждом запуске вводи токен заново.
Автозапуск выключен по умолчанию. Галочка запускает окно при входе текущего пользователя в Windows. Токен не сохраняется. Перед удалением или перемещением EXE отключи автозапуск. Если путь изменился, выключи и снова включи галочку в новой версии.
После запуска резервного сервера организатором можно включить галочку sync.143aim.club. Тогда клиент попробует этот адрес первым и при проблемах связи повторит запрос на 143aim.club. Нужен существующий токен.
Для отдельной копии Play Offline с UE4SS 4.0.0 закрой игру, выбери папку ue4ss вне steamapps, подключись и подтверди установку. UE4SS в комплект не входит.
Обновление. «Проверить обновления» ищет стабильные релизы Lite в GitHub. Скачай новый файл, закрой приложение и замени EXE. Автоматической установки нет.
Удаление. Если установлен мод, сначала закрой игру, останови синхронизацию, выбери ту же папку ue4ss и нажми «Удалить офлайн-мод». Если очередь не пуста, сначала дождись отправки. Для удаления самого клиента закрой окно и удали EXE. При необходимости отзови токен на сайте.
Тестовая сборка без цифровой подписи. Запуск в Windows и игре ещё не проверен.

## 0.5.1 QA: token and startup

**Сохранить токен в Windows** writes the token to Windows Credential Manager for the current Windows user on this device. It is not written to a config file. **Забыть токен** removes the local credential; revoke the token in **Мой бой** if you need to invalidate it on the server too. Uncheck autostart and forget the token before deleting the EXE.

Autostart opens the window and fills the saved token if present. It does not automatically send runs: verify the folder before pressing **Подключить**.
