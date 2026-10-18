# rgost — команды CLI и разработки. `make` или `make help` — список целей.
#
# Параметры передаются переменными:
#   make pdf DOC=docs/tz.md OUT=tz.pdf PDF_A=2b
#   make page PAGE=3 ENGINE=native
#   make init KIND=РЭ DIR=manual

# Документ, с которым работают цели (по умолчанию — демо).
DOC     ?= examples/demo/document.md
# Куда записать результат (PDF, .docx, PNG); пусто — рядом с исходником.
OUT     ?=
# Движок вёрстки: typst или native (учебный).
ENGINE  ?= typst
# PDF/A для архива: 2b, 2u, 3b; пусто — обычный PDF.
PDF_A   ?=
# Собрать PDF, даже если check нашёл ошибки: FORCE=1.
FORCE   ?=
# Страница и разрешение для make page.
PAGE    ?= 1
PPI     ?= 100
# Формат отчёта check: human или json.
FORMAT  ?= human
# Вид и каталог нового документа для make init.
KIND    ?= ТЗ
DIR     ?= новый-документ
# Файл Word для make import.
DOCX    ?=
# Порт редактора make edit (0 — любой свободный).
PORT    ?= 0
# TOML-профиль для make profile; пусто — встроенный ГОСТ Р 2.105-2019.
PROFILE ?=
# Собирать rgost в release: RELEASE=1 (дольше сборка, быстрее работа).
RELEASE ?=

RGOST := cargo run -q $(if $(RELEASE),--release) -p rgost-cli --

.DEFAULT_GOAL := help
.PHONY: help init check pdf export import page watch edit desktop mcp rules profile typst ir \
        bin release install test test-update fmt fmt-check clippy lint ci clean

## Документ

init: ## Создать каркас документа: KIND=ТЗ|ТУ|ПЗ|РЭ|ПМ DIR=каталог
	$(RGOST) init --kind $(KIND) $(DIR)

check: ## Проверить DOC по ГОСТ: FORMAT=human|json
	$(RGOST) check $(DOC) --format $(FORMAT)

pdf: ## Собрать PDF из DOC: OUT=файл.pdf PDF_A=2b FORCE=1 ENGINE=native
	$(RGOST) build $(DOC) --engine $(ENGINE) $(if $(OUT),-o $(OUT)) $(if $(PDF_A),--pdf-a $(PDF_A)) $(if $(FORCE),--force)

export: ## Экспортировать DOC в .docx (Word, LibreOffice): OUT=файл.docx
	$(RGOST) export $(DOC) $(if $(OUT),-o $(OUT))

import: ## Импортировать .docx в исходник: DOCX=файл.docx OUT=каталог FORCE=1
	@test -n "$(DOCX)" || { echo "укажите файл: make import DOCX=файл.docx"; exit 2; }
	$(RGOST) import "$(DOCX)" $(if $(OUT),-o $(OUT)) $(if $(FORCE),--force)

page: ## Страница DOC в PNG: PAGE=3 PPI=150 OUT=page.png ENGINE=native
	$(RGOST) render-page $(DOC) --page $(PAGE) --ppi $(PPI) --engine $(ENGINE) -o $(if $(OUT),$(OUT),page-$(PAGE).png)

watch: ## Пересобирать PDF при каждом сохранении DOC: OUT=файл.pdf
	$(RGOST) watch $(DOC) $(if $(OUT),-o $(OUT))

## Редакторы

edit: ## Редактор в браузере: PORT=4317 ENGINE=native
	$(RGOST) edit $(DOC) --port $(PORT) --engine $(ENGINE)

desktop: ## Десктопный редактор (окно без браузера): ENGINE=native
	$(RGOST) desktop $(DOC) --engine $(ENGINE)

## Справка и отладка

rules: ## Список правил check с пунктами стандарта
	$(RGOST) rules

profile: ## Действующий профиль оформления (JSON): PROFILE=свой.toml
	$(RGOST) profile $(PROFILE)

ir: ## Промежуточное представление DOC: нумерация, ссылки, замечания
	$(RGOST) dump-ir $(DOC)

typst: ## Разметка Typst, которую получает шаблон (отладка вёрстки)
	$(RGOST) typst $(DOC)

mcp: ## MCP-сервер на stdio (обычно его запускает агент по .mcp.json)
	$(RGOST) mcp

## Разработка

bin: ## Собрать бинарник target/debug/rgost
	cargo build -p rgost-cli

release: ## Собрать target/release/rgost
	cargo build --release -p rgost-cli

install: ## Установить rgost в ~/.cargo/bin
	cargo install --path crates/rgost-cli

test: ## Все тесты
	cargo test --workspace

test-update: ## Тесты с обновлением снимков insta (затем проверить git diff!)
	INSTA_UPDATE=always cargo test --workspace

fmt: ## Отформатировать код
	cargo fmt --all

fmt-check: ## Проверить форматирование
	cargo fmt --all --check

clippy: ## Линтер, предупреждения — ошибки
	cargo clippy --workspace --all-targets -- -D warnings

lint: fmt-check clippy ## Форматирование и линтер

ci: lint test ## То же, что в CI: форматирование, линтер, тесты

clean: ## Удалить target/
	cargo clean

help: ## Эта справка
	@echo "rgost — оформление текстовых документов по ГОСТ Р 2.105-2019"
	@echo "Использование: make <цель> [ПЕРЕМЕННАЯ=значение …]   (DOC=$(DOC))"
	@awk 'BEGIN {FS = ":.*## "} \
		/^## / {printf "\n%s\n", substr($$0, 4)} \
		/^[a-z-]+:.*## / {printf "  \033[1m%-12s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)
