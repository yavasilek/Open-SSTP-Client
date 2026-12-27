# Open SSTP Client для Android

**Open SSTP Client** — VPN-клиент для Android на основе [kittoku/Open-SSTP-Client](https://github.com/kittoku/Open-SSTP-Client) [версии 1.10.3](https://github.com/yavasilek/Open-SSTP-Client/tree/5f97511c3afff7dcf76b763882e0e29207ad1a36). Автор оригинала — [KOBAYASHI Ittoku](https://github.com/kittoku). Этот форк развивается независимо и сохраняет [лицензию MIT](LICENSE).

В ветке [`rust-android`](https://github.com/yavasilek/Open-SSTP-Client/tree/rust-android) сетевое ядро, управление профилями и интерфейс переписаны на **Rust**. Можно подключиться к SSTP-серверу на домашнем роутере и направить через него весь IPv4-трафик или только трафик выбранных приложений. Включать и выключать VPN можно прямо из шторки Android.

В `main` пока остаётся исходный код клиента 1.10.3. [Инструкция по подключению и настройке Keenetic](https://github.com/yavasilek/Open-SSTP-Client/tree/rust-android#интерфейс-на-rust).

## Скачать версию на Rust

[Тестовая сборка 1.10.4-rc5](https://github.com/yavasilek/Open-SSTP-Client/releases/tag/v1.10.4-rc5) для Android 6 и новее. Выберите один APK.

| Сборка | Для каких устройств |
| --- | --- |
| [ARM64 · 1,09 МБ](https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client/391475122aa3351bf6a4fb5a2b498c8747b3a4db/downloads/Open-SSTP-1.10.4-rc5-arm64.apk) | Смартфоны с 64-разрядной версией Android на процессоре ARM |
| [Универсальная · 3,45 МБ](https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client/391475122aa3351bf6a4fb5a2b498c8747b3a4db/downloads/Open-SSTP-1.10.4-rc5.apk) | ARM и x86, включая 32-битные устройства. Подойдёт, если вы не знаете архитектуру телефона |

[Контрольные суммы SHA-256](https://github.com/yavasilek/Open-SSTP-Client/blob/v1.10.4-rc5/downloads/SHA256SUMS-1.10.4-rc5.txt) · [Сборка из исходников](https://github.com/yavasilek/Open-SSTP-Client/blob/rust-android/CONTRIBUTING.md#building-the-android-app)

RC5 подписана тем же тестовым ключом, что и RC4. Обновление можно установить поверх RC4. У версии из Google Play может быть другая подпись. Перед удалением приложения сохраните профиль в безопасном месте. **В экспортированном JSON пароль записан открытым текстом.**

<img alt="Главная" src="https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client/391475122aa3351bf6a4fb5a2b498c8747b3a4db/images/rust-home.png" width="29%"> <img alt="Настройки" src="https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client/391475122aa3351bf6a4fb5a2b498c8747b3a4db/images/rust-settings.png" width="29%"> <img alt="Профили" src="https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client/391475122aa3351bf6a4fb5a2b498c8747b3a4db/images/rust-profiles.png" width="29%">

## Что изменилось

- **Сетевое ядро на Rust** обрабатывает SSTP, PPP, аутентификацию PAP, MS-CHAPv2 и EAP-MSCHAPv2, маршрутизацию и переподключение.
- Библиотека [rustls](https://github.com/rustls/rustls) обеспечивает поддержку **TLS 1.2 и 1.3**. Клиент проверяет цепочку сертификатов и по умолчанию сверяет имя VPN-сервера с сертификатом.
- Rust создаёт **интерфейс** из стандартных элементов Android через JNI. Добавлены русский язык, светлая и тёмная темы, поиск приложений, меню расширенных настроек и плитка VPN.
- Сохранена совместимость с **JSON-профилями** исходного клиента. При импорте применяются значения из файла.

Kotlin связывает Rust с Android. Он отвечает за жизненный цикл приложения и VPN-службы, разрешения, доступ к сертификатам и файлам, уведомления и работу системной плитки.

## Происхождение и лицензия

- [Документация исходного клиента 1.10.3](https://github.com/yavasilek/Open-SSTP-Client/blob/5f97511c3afff7dcf76b763882e0e29207ad1a36/README.md)
- [Исходный репозиторий kittoku/Open-SSTP-Client](https://github.com/kittoku/Open-SSTP-Client) · [Участники проекта](CONTRIBUTORS.md)
- [Версия на Rust от yavasilek](https://github.com/yavasilek/Open-SSTP-Client/tree/rust-android)

[MIT License](LICENSE) · Copyright (c) 2019 KOBAYASHI Ittoku
